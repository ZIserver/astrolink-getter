//! AstroLink 获取器 — AstroBox API Level 4 插件（Rust 组件）
//!
//! 按设备机型与固件匹配安装表盘，并通过 mass 直接写入指定的 watchface id
//! （`canopus_manager` / `astrolink115`），不进入安装队列。

wit_bindgen::generate!({
    path: "wit",
    world: "psys-world-v4",
    generate_all,
});

use std::sync::Mutex;
use std::io::Cursor;

use astrobox::psys_host_v4::interconnect;
use astrobox::psys_host_v4::mass::{self, DataType, SendOptions};
use astrobox::psys_host_v4::{device, dialog, register, thirdpartyapp, timer, transport, watchface};
use astrobox::psys_host_v4::ui::{self, Element, ElementType, FlexDirection};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use exports::astrobox::psys_plugin_v4::{event, lifecycle};
use sha2::{Digest, Sha256};
use waki::{Client, Method};

const ROOTS: [&str; 5] = [
    "https://ziserver.github.io/astrolink-getter/",
    "https://fastly.jsdelivr.net/gh/ZIserver/astrolink-getter@main/",
    "https://gcore.jsdelivr.net/gh/ZIserver/astrolink-getter@main/",
    "https://ghproxy.net/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/",
    "https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/",
];
const OFFICIAL_MANAGER_URL: &str =
    "https://abox.run/open?source=resv2&id=canopus_manager&provider=OfficialV2";
const MANAGER_ID: &str = "canopus_manager";
const ASTROLINK_FACE_ID: &str = "astrolink115";
const UA: &str = "AstroLink-Companion/0.1.24";
const PROGRESS_EVENT: &str = "astrolink.getter.progress";
const RINGCHAT_PACKAGE: &str = "top.zhsdev.ringchat";
const AVATAR_PROTOCOL: &str = "ringchat.avatar";
const AVATAR_CHUNK_BYTES: usize = 2048;
const AVATAR_SIZE: u32 = 64;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Model {
    #[default]
    Unknown,
    Band9,
    Band9Pro,
    Band10,
    Band10Pro,
    Band11,
}

impl Model {
    fn key(self) -> Option<&'static str> {
        match self {
            Model::Band9 => Some("xiaomi-band-9"),
            Model::Band9Pro => Some("xiaomi-band-9-pro"),
            Model::Band10 => Some("xiaomi-band-10"),
            Model::Band10Pro => Some("xiaomi-band-10-pro"),
            Model::Band11 => Some("xiaomi-band-11"),
            Model::Unknown => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Model::Band9 => "小米手环 9 / NFC",
            Model::Band9Pro => "小米手环 9 Pro",
            Model::Band10 => "小米手环 10",
            Model::Band10Pro => "小米手环 10 Pro",
            Model::Band11 => "小米手环 11",
            Model::Unknown => "未知机型",
        }
    }
}

fn detect_model(name: &str) -> Model {
    let compact: String = name
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .collect::<String>()
        .to_lowercase();
    if compact.contains("9pro") || compact.contains("n67") {
        Model::Band9Pro
    } else if compact.contains("10pro") || compact.contains("p67") {
        Model::Band10Pro
    } else if compact.contains("11") || compact.contains("q66") {
        Model::Band11
    } else if compact.contains("10") || compact.contains("o66") {
        Model::Band10
    } else if compact.contains("band9") || compact.contains("手环9") || compact.contains("9nfc") || compact.contains("n66") {
        Model::Band9
    } else {
        Model::Unknown
    }
}

/// Ask the watch over Xiaomi Vela protobuf: WearPacket{type:SYSTEM,id:2} → DeviceInfo.
/// `DeviceInfo.model` is a real model string, unlike `device.name` (a user display alias).
async fn query_device_identity(addr: &str) -> Option<(String, String)> {
    const REQUEST_JSON: &str = r#"{"type":"SYSTEM","id":2}"#;
    let wire = transport::from_json(
        transport::Protocol::XiaomiVelaV5Protobuf,
        REQUEST_JSON,
    )
    .ok()?;
    let response = transport::request(addr.to_string(), wire).await.ok()?;
    let text = transport::to_json(transport::Protocol::XiaomiVelaV5Protobuf, &response);
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    fn walk(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
        match value {
            serde_json::Value::Object(map) => {
                for key in keys {
                    if let Some(text) = map.get(*key).and_then(|v| v.as_str()) {
                        if !text.trim().is_empty() {
                            return Some(text.to_string());
                        }
                    }
                }
                map.values().find_map(|value| walk(value, keys))
            }
            serde_json::Value::Array(items) => items.iter().find_map(|value| walk(value, keys)),
            _ => None,
        }
    }
    let model = walk(&value, &["model", "productDevice", "product_device"]).unwrap_or_default();
    let firmware = walk(&value, &["firmwareVersion", "firmware_version"]).unwrap_or_default();
    Some((model, firmware))
}

fn refine_model(current: Model, raw: &str) -> Model {
    let detected = detect_model(raw);
    if detected != Model::Unknown { detected } else { current }
}

#[derive(Clone)]
struct FaceVariant {
    firmware: String,
    file: String,
    size: u64,
    sha256: String,
}

#[derive(Clone)]
struct Item {
    id: String,
    name: String,
    kind: String,
    description: String,
    version: String,
    file: String,
    size: u64,
    sha256: String,
    faces: Vec<FaceVariant>,
    models: Vec<String>,
}

impl Item {
    fn matches(&self, model: Model) -> bool {
        self.models.is_empty()
            || model
                .key()
                .is_some_and(|key| self.models.iter().any(|candidate| candidate == key))
    }
}

#[derive(Clone, Default)]
struct State {
    element_id: Option<String>,
    items: Vec<Item>,
    device_name: String,
    device_addr: String,
    model: Model,
    firmware: String,
    message: String,
    busy: usize,
    installing: bool,
    progress: Option<f32>,
    progress_label: String,
    avatar_busy: bool,
    avatar_progress: Option<f32>,
    avatar_status: String,
    avatar_error: bool,
    avatar_preview: Option<String>,
    avatar_pending: Option<Vec<u8>>,
    avatar_waiting_ready: bool,
    avatar_wait_started: u32,
    avatar_queue: Vec<String>,
    avatar_queue_index: usize,
    avatar_transfer_id: String,
    avatar_waiting_ack: bool,
    avatar_last_sent_tick: u32,
    avatar_retry_count: u8,
    timer_ticks: u32,
    loaded: bool,
    /// 有一次 DeviceInfo 请求正在等回包。没有这个标志时 timer 每 3 秒
    /// 都会再发一次，权限弹窗会把它们叠在一起。
    probing: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|poison| poison.into_inner());
    let state = guard.get_or_insert_with(State::default);
    f(state)
}

fn http_get(url: &str) -> Result<Vec<u8>, String> {
    let client = Client::new();
    let response = client
        .request(Method::Get, url)
        .header(waki::header::USER_AGENT, UA)
        .send()
        .map_err(|error| format!("网络错误：{error}"))?;
    let status = response.status_code();
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    response.body().map_err(|error| format!("读取响应失败：{error}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn parse_index(bytes: &[u8]) -> Result<Vec<Item>, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|error| format!("index.json 解析失败：{error}"))?;
    let array = value
        .get("items")
        .and_then(|value| value.as_array())
        .ok_or_else(|| "index.json 缺少 items".to_string())?;
    let mut items = Vec::new();
    for item in array {
        let text = |key: &str| item.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let models = item
            .get("models")
            .and_then(|value| value.as_array())
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let faces = item
            .get("faces")
            .and_then(|value| value.as_array())
            .map(|values| {
                values
                    .iter()
                    .filter_map(|face| {
                        let firmware = face.get("firmware")?.as_str()?.to_string();
                        let file = face.get("file")?.as_str()?.to_string();
                        if firmware.is_empty() || file.is_empty() {
                            return None;
                        }
                        Some(FaceVariant {
                            firmware,
                            file,
                            size: face.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                            sha256: face.get("sha256").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        items.push(Item {
            id: text("id"),
            name: text("name"),
            kind: text("type"),
            description: text("description"),
            version: text("version"),
            file: text("file"),
            size: item.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
            sha256: text("sha256").to_ascii_lowercase(),
            faces,
            models,
        });
    }
    Ok(items)
}

async fn refresh_device() -> bool {
    // Query the device list first. When no band is connected, publish that
    // state and return immediately: never block on HTTP/index loading just to
    // render the disconnected page.
    let devices = device::get_connected_device_list().await;
    let (device_name, device_addr) = match devices.first() {
        Some(first) => (first.name.clone(), first.addr.clone()),
        None => ("未连接设备".to_string(), String::new()),
    };
    let model = detect_model(&device_name);
    let connected = !device_addr.is_empty();
    with_state(|state| {
        let same_device = state.device_addr == device_addr;
        state.device_name = device_name;
        state.device_addr = device_addr.clone();
        if !same_device || !connected {
            state.firmware.clear();
            state.model = model;
            state.probing = false;
        } else if state.model == Model::Unknown {
            state.model = model;
        }
        if !connected {
            state.items.clear();
            state.busy = 0;
            state.progress = None;
            state.progress_label.clear();
            state.message = "在 AstroBox 连接手环后，这里会自动刷新。".to_string();
        }
        state.loaded = true;
    });
    connected
}

async fn refresh_index() {
    let mut fetched: Option<Vec<Item>> = None;
    let mut error = String::new();
    for base in ROOTS {
        let url = format!("{base}index.json");
        match http_get(&url) {
            Ok(bytes) => match parse_index(&bytes) {
                Ok(items) if !items.is_empty() => {
                    fetched = Some(items);
                    break;
                }
                Ok(_) => error = "index.json 没有资源".to_string(),
                Err(value) => error = value,
            },
            Err(value) => error = value,
        }
    }

    // Publish the device list first: any watchface/transport permission prompt must
    // not leave the UI stuck on "未连接设备".
    with_state(|state| {
        if let Some(items) = fetched {
            state.items = items;
            if state.message.starts_with("拉取在线源失败") || state.message.starts_with("index.json") {
                state.message.clear();
            }
        } else if state.items.is_empty() {
            state.message = format!("拉取在线源失败：{error}");
        }
        state.loaded = true;
    });
}

async fn refresh() {
    if !refresh_device().await {
        return;
    }
    // 读固件放在 index HTTP 之前：在线源慢/挂住时不能连带把固件读取卡住。
    // 调用方（timer 的 waiting 分支、on_load）本来就要读固件；已有在途请求时不重复发。
    if with_state(|state| state.firmware.is_empty() && !state.probing) {
        // 用 spawn 让探针和 index HTTP 并发跑：等权限弹窗时在线列表也照常出来。
        wit_bindgen::spawn(async {
            probe_device_identity().await;
        });
    }
    refresh_index().await;
}

async fn manual_refresh() {
    let blocked = with_state(|state| state.installing || state.busy != 0 || state.avatar_busy);
    if blocked {
        with_state(|state| {
            state.message = "当前任务进行中，完成后再刷新列表".to_string();
        });
        render_current().await;
        return;
    }
    with_state(|state| state.message = "正在刷新设备与在线源…".to_string());
    render_current().await;
    // 手动刷新总是重新读一次固件。旧版的 refresh() 只拉设备列表和在线源，
    // 同地址时也不会清 firmware，所以点刷新并不会重新发 DeviceInfo 请求。
    if refresh_device().await {
        wit_bindgen::spawn(async {
            probe_device_identity().await;
        });
        refresh_index().await;
    }
    with_state(|state| {
        if state.message == "正在刷新设备与在线源…" {
            state.message.clear();
        }
    });
    render_current().await;
}

async fn install_failed(message: String) {
    with_state(|state| {
        state.busy = 0;
        state.progress = None;
        state.progress_label.clear();
        state.message = message;
    });
    render_current().await;
}

async fn perform_install(index: usize) {
    let (item, addr, firmware) = with_state(|state| {
        let Some(item) = state.items.get(index).cloned() else {
            return (None, String::new(), String::new());
        };
        (
            Some(item),
            state.device_addr.clone(),
            state.firmware.clone(),
        )
    });
    let Some(item) = item else { return; };
    let selected_face = if item.kind == "canopus" {
        item.faces
            .iter()
            .find(|face| {
                if firmware.is_empty() {
                    item.faces.len() == 1
                } else {
                    firmware == face.firmware || firmware.contains(&face.firmware)
                }
            })
            .cloned()
    } else {
        None
    };
    if item.kind == "canopus" && selected_face.is_none() {
        install_failed(if firmware.is_empty() {
            "正在读取手环固件版本，请稍后重试".to_string()
        } else {
            format!("暂无适配固件 {firmware} 的安装表盘")
        })
        .await;
        return;
    }

    // Explicit watchface ids are carried over MASS itself. The queue path drops
    // the custom id and registers the face under its numeric internal id.
    let (watchface_id, face_kind) = if item.kind == "canopus" {
        (Some(ASTROLINK_FACE_ID.to_string()), 2u8)
    } else if item.id == MANAGER_ID {
        (Some(MANAGER_ID.to_string()), 1u8)
    } else {
        (None, 0u8)
    };

    with_state(|state| {
        state.busy = index + 1;
        state.message = format!("正在下载 {} 的安装表盘…", item.name);
        state.progress = None;
        state.progress_label.clear();
    });
    render_current().await;

    let download_file = if let Some(face) = &selected_face {
        face.file.as_str()
    } else {
        item.file.as_str()
    };
    let mut downloaded = None;
    let mut last_error = String::new();
    for base in ROOTS {
        match http_get(&format!("{base}{download_file}")) {
            Ok(bytes) if !bytes.is_empty() => {
                downloaded = Some(bytes);
                break;
            }
            Ok(_) => last_error = "下载内容为空".to_string(),
            Err(error) => last_error = error,
        }
    }
    let Some(bytes) = downloaded else {
        install_failed(format!("下载失败：{last_error}")).await;
        return;
    };
    let expected_size = selected_face.as_ref().map_or(item.size, |face| face.size);
    if expected_size > 0 && bytes.len() as u64 != expected_size {
        install_failed(format!(
            "安装表盘大小不匹配：{} != {}",
            bytes.len(),
            expected_size
        ))
        .await;
        return;
    }
    let expected_sha = if let Some(face) = &selected_face {
        face.sha256.as_str()
    } else {
        item.sha256.as_str()
    };
    if !expected_sha.is_empty() && sha256_hex(&bytes) != expected_sha {
        install_failed("安装表盘校验失败，请重试".to_string()).await;
        return;
    }
    let Some(face_id) = watchface_id.clone() else {
        install_failed("未知的安装表盘类型".to_string()).await;
        return;
    };

    with_state(|state| {
        state.progress = Some(0.0);
        state.progress_label = if face_kind == 2 {
            "正在写入 AstroLink 安装表盘".to_string()
        } else {
            "正在写入 Canopus 安装表盘".to_string()
        };
        state.message.clear();
    });
    render_current().await;

    let options = SendOptions {
        watchface_id,
        package_name: None,
        progress_event: Some(PROGRESS_EVENT.to_string()),
    };
    match mass::send(
        addr.clone(),
        DataType::Watchface,
        bytes,
        options,
    )
    .await
    {
        Ok(()) => {
            with_state(|state| {
                state.busy = 0;
                state.progress = Some(1.0);
                state.progress_label = "安装完成".to_string();
            });
            after_install_success(addr, face_id, face_kind).await;
        }
        Err(error) => {
            install_failed(format!("安装失败：{error}")).await;
        }
    }
}

/// Host wrapper for the MASS progress event:
/// {"host":true,"eventName":"astrolink.getter.progress","payload":"{\\"progress\\":0.42}"}.
fn parse_progress_event(payload: &str) -> Option<f32> {
    if payload.len() > 4096 {
        return None;
    }
    let outer: serde_json::Value = serde_json::from_str(payload).ok()?;
    if outer.get("host").and_then(|v| v.as_bool()) != Some(true)
        || outer.get("eventName").and_then(|v| v.as_str()) != Some(PROGRESS_EVENT)
    {
        return None;
    }
    let inner: serde_json::Value =
        serde_json::from_str(outer.get("payload")?.as_str()?).ok()?;
    inner
        .get("progress")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .map(|v| (v as f32).clamp(0.0, 1.0))
}

/// MASS send returns only after the device acknowledged the watchface install.
/// The face is now on the band; switch to it so the user can press Run. v4 WIT
/// has no delete-watchface API, so the installer face cannot be auto removed.
async fn after_install_success(addr: String, face_id: String, face_kind: u8) {
    let final_message: String;
    match watchface::get_watchface_list(addr.clone()).await {
        Ok(list) if list.iter().any(|face| face.id == face_id) => {
            match watchface::set_current_watchface(addr.clone(), face_id.clone()).await {
                Ok(_) if face_kind == 2 => {
                    final_message = "已切换到安装表盘，请在表盘运行「Run」；完成后到 Canopus 管理器启用并重启。".to_string();
                }
                Ok(_) => {
                    final_message = "已切换到 Canopus 安装表盘，请在表盘运行「Run」。".to_string();
                }
                Err(error) => {
                    final_message = format!("安装成功，但切换表盘失败：{error}。请手动切换到安装表盘运行。");
                }
            }
        }
        Ok(_) => {
            final_message = "安装成功，但表盘列表暂未出现安装表盘，请稍后刷新。".to_string();
        }
        Err(error) => {
            final_message = format!("安装成功，但读取表盘列表失败：{error}。");
        }
    }
    with_state(|state| {
        state.busy = 0;
        state.progress = Some(1.0);
        state.progress_label = "安装完成".to_string();
        state.message = final_message;
    });
    render_current().await;
}

fn prepare_avatar_jpeg(input: &[u8]) -> Result<Vec<u8>, String> {
    if input.is_empty() {
        return Err("图片内容为空".to_string());
    }
    if input.len() > 24 * 1024 * 1024 {
        return Err("图片过大，请选择 24 MB 以内的图片".to_string());
    }
    let source = image::load_from_memory(input)
        .map_err(|_| "无法读取图片，仅支持 PNG 或 JPEG".to_string())?;
    let resized = source
        .resize_to_fill(
            AVATAR_SIZE,
            AVATAR_SIZE,
            image::imageops::FilterType::Lanczos3,
        )
        .to_rgb8();
    let image = image::DynamicImage::ImageRgb8(resized);
    for quality in [82u8, 72, 60] {
        let mut output = Cursor::new(Vec::new());
        let mut encoder =
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality);
        encoder
            .encode_image(&image)
            .map_err(|error| format!("头像编码失败：{error}"))?;
        let bytes = output.into_inner();
        // Keep the relay-synced avatar small even for detailed photos.
        if bytes.len() <= 1800 || quality == 60 {
            return Ok(bytes);
        }
    }
    Err("头像编码失败".to_string())
}

fn avatar_messages(image_bytes: &[u8]) -> Result<Vec<String>, String> {
    if image_bytes.is_empty() {
        return Err("头像内容为空".to_string());
    }
    let digest = sha256_hex(image_bytes);
    let transfer_id: String = digest.chars().take(16).collect();
    let chunks = image_bytes.chunks(AVATAR_CHUNK_BYTES).count();
    let mut messages = Vec::with_capacity(chunks + 2);
    messages.push(
        serde_json::json!({
            "t": AVATAR_PROTOCOL,
            "v": 1,
            "type": "header",
            "id": transfer_id,
            "name": "avatar.jpg",
            "size": image_bytes.len(),
            "chunkSize": AVATAR_CHUNK_BYTES,
            "chunks": chunks,
            "sha256": digest,
        })
        .to_string(),
    );
    for (index, chunk) in image_bytes.chunks(AVATAR_CHUNK_BYTES).enumerate() {
        messages.push(
            serde_json::json!({
                "t": AVATAR_PROTOCOL,
                "v": 1,
                "type": "data",
                "id": transfer_id,
                "index": index,
                "data": BASE64.encode(chunk),
            })
            .to_string(),
        );
    }
    messages.push(
        serde_json::json!({
            "t": AVATAR_PROTOCOL,
            "v": 1,
            "type": "end",
            "id": transfer_id,
            "chunks": chunks,
            "sha256": digest,
        })
        .to_string(),
    );
    Ok(messages)
}

fn parse_avatar_control(payload: &str) -> Option<(String, i64, String)> {
    if payload.len() > 4096 {
        return None;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return None;
    };
    if value.get("t").and_then(|v| v.as_str()) != Some(AVATAR_PROTOCOL)
        || value.get("v").and_then(|v| v.as_u64()) != Some(1)
    {
        return None;
    }
    let kind = value.get("type").and_then(|v| v.as_str())?.to_string();
    let n = value.get("n").and_then(|v| v.as_i64()).unwrap_or(-1);
    let id = value.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    Some((kind, n, id))
}

fn reset_avatar_outbox(state: &mut State) {
    state.avatar_queue.clear();
    state.avatar_queue_index = 0;
    state.avatar_transfer_id.clear();
    state.avatar_waiting_ack = false;
    state.avatar_retry_count = 0;
}

async fn avatar_pick_failed(message: String, error: bool) {
    with_state(|state| {
        state.avatar_busy = false;
        state.avatar_waiting_ready = false;
        state.avatar_progress = None;
        reset_avatar_outbox(state);
        state.avatar_status = message;
        state.avatar_error = error;
    });
    render_current().await;
}

async fn choose_avatar() {
    let occupied = with_state(|state| {
        state.avatar_busy || state.installing || state.busy != 0
    });
    if occupied {
        with_state(|state| {
            state.avatar_status = "请等待当前安装或上传完成".to_string();
            state.avatar_error = false;
        });
        render_current().await;
        return;
    }
    let addr = with_state(|state| state.device_addr.clone());
    if addr.is_empty() {
        with_state(|state| {
            state.avatar_status = "请先在 AstroBox 连接手环".to_string();
            state.avatar_error = true;
        });
        render_current().await;
        return;
    }

    with_state(|state| {
        state.avatar_busy = true;
        state.avatar_progress = None;
        state.avatar_status = "请选择 PNG / JPEG 图片".to_string();
        state.avatar_error = false;
    });
    render_current().await;

    let picked = dialog::pick_file(
        dialog::PickConfig {
            read: true,
            copy_to: None,
        },
        dialog::FilterConfig {
            multiple: false,
            extensions: vec!["png".to_string(), "jpg".to_string(), "jpeg".to_string()],
            default_directory: String::new(),
            default_file_name: String::new(),
        },
    )
    .await;
    let picked = match picked {
        Ok(picked) => picked,
        Err(error) => {
            let canceled = error.to_ascii_lowercase().contains("cancel");
            avatar_pick_failed(
                if canceled {
                    "已取消选择头像".to_string()
                } else {
                    format!("选择图片失败：{error}")
                },
                !canceled,
            )
            .await;
            return;
        }
    };
    if picked.data.is_empty() {
        avatar_pick_failed("未选择头像".to_string(), false).await;
        return;
    }
    let jpeg = match prepare_avatar_jpeg(&picked.data) {
        Ok(jpeg) => jpeg,
        Err(error) => {
            avatar_pick_failed(error, true).await;
            return;
        }
    };
    if let Err(error) = avatar_messages(&jpeg) {
        avatar_pick_failed(error, false).await;
        return;
    }
    let preview = format!("data:image/jpeg;base64,{}", BASE64.encode(&jpeg));
    let kb = ((jpeg.len() as f32 / 1024.0).max(0.1)).round() as u32;
    with_state(|state| {
        state.avatar_busy = false;
        state.avatar_pending = Some(jpeg);
        state.avatar_preview = Some(preview);
        state.avatar_progress = None;
        state.avatar_status = format!("已选择图片 · {kb} KB · 点击「确认上传」后发送");
        state.avatar_error = false;
        state.avatar_waiting_ready = false;
    });
    render_current().await;
}

fn cancel_pending_avatar() {
    with_state(|state| {
        if state.avatar_busy {
            return;
        }
        state.avatar_pending = None;
        state.avatar_preview = None;
        state.avatar_progress = None;
        state.avatar_status = "已取消上传".to_string();
        state.avatar_error = false;
        state.avatar_waiting_ready = false;
    });
}

async fn pump_avatar_outbox() {
    let Some((addr, message, index, total)) = with_state(|state| {
        if !state.avatar_busy || state.avatar_waiting_ack {
            return None;
        }
        let message = state.avatar_queue.get(state.avatar_queue_index)?.clone();
        Some((
            state.device_addr.clone(),
            message,
            state.avatar_queue_index,
            state.avatar_queue.len(),
        ))
    }) else {
        return;
    };
    if addr.is_empty() {
        avatar_pick_failed("连接已断开，请重新连接手环".to_string(), true).await;
        return;
    }
    match interconnect::send_qaic_message(addr, RINGCHAT_PACKAGE.to_string(), message).await {
        Ok(()) => {
            with_state(|state| {
                state.avatar_waiting_ack = true;
                state.avatar_last_sent_tick = state.timer_ticks;
                state.avatar_progress = Some(0.05 + 0.93 * (index as f32 / total.max(1) as f32));
                state.avatar_status = if index == 0 {
                    "正在发送头像信息…".to_string()
                } else if index + 1 >= total {
                    "正在确认头像同步…".to_string()
                } else {
                    format!("正在发送头像… {}/{}", index, total.saturating_sub(2))
                };
            });
            render_current().await;
        }
        Err(error) => {
            avatar_pick_failed(
                format!("发送失败：{error}。请确认手环亮屏并打开同步页面后重试。"),
                true,
            )
            .await;
        }
    }
}

async fn send_pending_avatar() {
    let (addr, jpeg) = with_state(|state| {
        (state.device_addr.clone(), state.avatar_pending.clone())
    });
    if addr.is_empty() {
        avatar_pick_failed("连接已断开，请重新连接手环".to_string(), true).await;
        return;
    }
    let Some(jpeg) = jpeg else {
        avatar_pick_failed("没有待上传的头像，请重新选择图片".to_string(), true).await;
        return;
    };
    let messages = match avatar_messages(&jpeg) {
        Ok(messages) => messages,
        Err(error) => {
            avatar_pick_failed(error, true).await;
            return;
        }
    };
    let total = messages.len();
    let transfer_id: String = sha256_hex(&jpeg).chars().take(16).collect();
    with_state(|state| {
        state.avatar_busy = true;
        state.avatar_waiting_ready = false;
        state.avatar_progress = Some(0.03);
        state.avatar_status = format!("正在同步头像，共 {} 段…", total.saturating_sub(2));
        state.avatar_error = false;
        state.avatar_queue = messages;
        state.avatar_queue_index = 0;
        state.avatar_transfer_id = transfer_id;
        state.avatar_waiting_ack = false;
        state.avatar_last_sent_tick = state.timer_ticks;
        state.avatar_retry_count = 0;
    });
    render_current().await;
    pump_avatar_outbox().await;
}

async fn confirm_avatar_upload() {
    let (addr, pending, occupied) = with_state(|state| {
        (
            state.device_addr.clone(),
            state.avatar_pending.is_some(),
            state.avatar_busy || state.installing || state.busy != 0,
        )
    });
    if occupied {
        with_state(|state| {
            state.avatar_status = "请等待当前安装或上传完成".to_string();
            state.avatar_error = false;
        });
        render_current().await;
        return;
    }
    if !pending {
        with_state(|state| {
            state.avatar_status = "请先选择头像".to_string();
            state.avatar_error = false;
        });
        render_current().await;
        return;
    }
    if addr.is_empty() {
        avatar_pick_failed("连接已断开，请重新连接手环".to_string(), true).await;
        return;
    }

    with_state(|state| {
        state.avatar_busy = true;
        state.avatar_waiting_ready = false;
        state.avatar_progress = Some(0.01);
        state.avatar_status = "正在打开手环「头像同步」页面…".to_string();
        state.avatar_error = false;
    });
    render_current().await;

    if let Err(error) =
        register::register_interconnect_recv(addr.clone(), RINGCHAT_PACKAGE.to_string()).await
    {
        avatar_pick_failed(format!("注册手环通信失败：{error}"), true).await;
        return;
    }
    let apps = match thirdpartyapp::get_thirdparty_app_list(addr.clone()).await {
        Ok(apps) => apps,
        Err(error) => {
            avatar_pick_failed(format!("读取手环应用列表失败：{error}"), true).await;
            return;
        }
    };
    let Some(app) = apps
        .into_iter()
        .find(|app| app.package_name == RINGCHAT_PACKAGE)
    else {
        avatar_pick_failed(
            "手环未安装「环聊」快应用，请先安装 0.1.29 或更新版本".to_string(),
            true,
        )
        .await;
        return;
    };
    with_state(|state| {
        state.avatar_waiting_ready = true;
        state.avatar_wait_started = state.timer_ticks;
        state.avatar_progress = Some(0.02);
        state.avatar_status = "已打开手环同步页面，等待手环确认…".to_string();
        state.avatar_error = false;
    });
    if let Err(error) = thirdpartyapp::launch_qa(addr, app, "pages/avatar-sync".to_string()).await {
        avatar_pick_failed(format!("打开手环同步页面失败：{error}"), true).await;
        return;
    }
    render_current().await;
}

async fn install(index: usize) {
    let occupied = with_state(|state| {
        let occupied = state.installing || state.busy != 0;
        if !occupied {
            state.installing = true;
        }
        occupied
    });
    if occupied {
        with_state(|state| state.message = "已有安装任务正在进行，请稍候".to_string());
        render_current().await;
        return;
    }
    install_inner(index).await;
    with_state(|state| state.installing = false);
    render_current().await;
}

async fn install_inner(index: usize) {
    let (item, addr, model) = with_state(|state| {
        let item = state.items.get(index).cloned();
        (item, state.device_addr.clone(), state.model)
    });
    let Some(item) = item else { return; };
    if addr.is_empty() {
        with_state(|state| state.message = "请先在 AstroBox 连接手环".to_string());
        render_current().await;
        return;
    }
    if item.id == MANAGER_ID && model != Model::Band9 {
        with_state(|state| state.message = "Canopus 魔改安装表盘仅对小米手环 9 / NFC 开放".to_string());
        render_current().await;
        return;
    }

    if item.id.starts_with("astrolink") {
        match watchface::get_watchface_list(addr.clone()).await {
            Ok(list) if list.iter().any(|face| face.id == MANAGER_ID) => {}
            Ok(_) if model == Model::Band9 => {
                with_state(|state| {
                    state.message = "未安装 Canopus 管理器，正在自动获取…".to_string()
                });
                let manager_index = with_state(|state| {
                    state.items.iter().position(|candidate| candidate.id == MANAGER_ID)
                });
                if let Some(manager_index) = manager_index {
                    perform_install(manager_index).await;
                } else {
                    with_state(|state| state.message = "在线源缺少 Canopus 管理器".to_string());
                    render_current().await;
                }
                return;
            }
            Ok(_) => {
                dialog::open_url(OFFICIAL_MANAGER_URL);
                with_state(|state| {
                    state.message = "未安装 Canopus 管理器，已打开官方安装页".to_string()
                });
                render_current().await;
                return;
            }
            Err(error) => {
                with_state(|state| state.message = format!("读取表盘列表失败：{error}"));
                render_current().await;
                return;
            }
        }
    }

    perform_install(index).await;
}

fn text_element(content: &str, size: u32, color: &str) -> Element {
    Element::new(ElementType::P, Some(content))
        .size(size)
        .text_color(color)
}

fn ui_text(content: &str, size: u32, color: &str, classes: &str) -> Element {
    text_element(content, size, color).prop("class", classes)
}

fn ui_dot(size: u32, color: &str) -> Element {
    Element::new(ElementType::Div, None)
        .width(size)
        .height(size)
        .radius(size / 2)
        .bg(color)
}

fn ui_badge(content: &str, mono: bool, color: &str, bg: &str, border: &str) -> Element {
    let badge = Element::new(ElementType::Div, None)
        .flex()
        .align_center()
        .padding_top(5)
        .padding_bottom(5)
        .padding_left(10)
        .padding_right(10)
        .radius(999)
        .bg(bg)
        .border(1, border);
    badge.child(ui_text(
        content,
        10,
        color,
        if mono { "font-mono" } else { "font-medium" },
    ));
    badge
}

fn ui_section(label: &str, trailing: &str) -> Element {
    let row = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .width_full();
    row.child(
        ui_text(label, 10, "#71717A", "font-mono tracking-wide").flex_grow(1.0),
    );
    if !trailing.is_empty() {
        row.child(ui_text(trailing, 10, "#71717A", "font-mono"));
    }
    row
}

fn refresh_button() -> Element {
    Element::new(ElementType::Button, Some("刷新"))
        .on(ui::Event::Click, "refresh")
        .padding_top(7)
        .padding_bottom(7)
        .padding_left(13)
        .padding_right(13)
        .radius(10)
        .bg("#18181B")
        .border(1, "#3F3F46")
        .text_color("#FAFAFA")
        .size(11)
        .prop("class", "font-semibold")
}

fn brand_header(connected: bool) -> Element {
    let header = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .gap(12)
        .width_full();

    let mark = Element::new(ElementType::Div, None)
        .flex()
        .align_center()
        .justify_center()
        .width(42)
        .height(42)
        .radius(14)
        .bg("#FAFAFA");
    mark.child(ui_text("A", 22, "#09090B", "font-semibold tracking-tight"));
    header.child(mark);

    let titles = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(2)
        .flex_grow(1.0);
    titles.child(ui_text(
        "环聊同步器",
        18,
        "#FAFAFA",
        "font-semibold tracking-tight",
    ));
    titles.child(ui_text(
        "ASTROLINK / INSTALLER",
        10,
        "#71717A",
        "font-mono tracking-wide",
    ));
    header.child(titles);

    let (label, color) = if connected {
        ("已连接", "#30D158")
    } else {
        ("未连接", "#71717A")
    };
    let status = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .gap(6)
        .padding_top(7)
        .padding_bottom(7)
        .padding_left(10)
        .padding_right(10)
        .radius(999)
        .bg("#111113")
        .border(1, "#27272A");
    status.child(ui_dot(6, color));
    status.child(ui_text(label, 11, "#D4D4D8", "font-medium"));
    header.child(status);
    header
}

fn notice_card(message: &str) -> Element {
    let (color, tint) = if message.contains("失败")
        || message.contains("错误")
        || message.contains("不匹配")
        || message.contains("缺少")
        || message.contains("拒")
    {
        ("#FF453A", "#1C1215")
    } else if message.contains("已切换")
        || message.contains("完成")
        || message.contains("成功")
    {
        ("#30D158", "#101B15")
    } else if message.contains("等待")
        || message.contains("正在")
        || message.contains("请先")
        || message.contains("已有")
        || message.contains("未安装")
    {
        ("#0A84FF", "#0E1824")
    } else {
        ("#A1A1AA", "#111113")
    };
    let notice = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .gap(10)
        .padding(14)
        .radius(16)
        .bg(tint)
        .border(1, "#27272A")
        .width_full();
    notice.child(ui_dot(7, color));
    notice.child(ui_text(message, 12, "#E4E4E7", "leading-relaxed").flex_grow(1.0));
    notice
}

fn offline_panel(message: &str) -> Element {
    let panel = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .align_center()
        .gap(8)
        .padding_top(28)
        .padding_bottom(28)
        .padding_left(24)
        .padding_right(24)
        .radius(22)
        .bg("#111113")
        .border(1, "#27272A")
        .width_full();
    panel.child(ui_text("NO DEVICE", 10, "#71717A", "font-mono tracking-wide"));
    panel.child(ui_text(
        "未连接手环",
        20,
        "#FAFAFA",
        "font-semibold tracking-tight",
    ));
    panel.child(
        ui_text(
            if message.is_empty() {
                "在 AstroBox 连接手环后，这里会自动刷新。"
            } else {
                message
            },
            12,
            "#A1A1AA",
            "text-center",
        )
        .width_full(),
    );
    panel.child(refresh_button());
    panel
}

fn progress_card(label: &str, pct: u32) -> Element {
    let bar = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(12)
        .padding(18)
        .radius(20)
        .bg("#111113")
        .border(1, "#27272A")
        .width_full();
    let row = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .width_full();
    row.child(ui_text(label, 12, "#FAFAFA", "font-semibold").flex_grow(1.0));
    row.child(ui_text(
        &format!("{pct}%"),
        18,
        "#30D158",
        "font-semibold tabular-nums",
    ));
    bar.child(row);
    bar.child(
        Element::new(ElementType::Progress, None)
            .prop("value", &pct.to_string())
            .width_full(),
    );
    bar
}

fn card(index: usize, item: &Item, busy: bool) -> Element {
    let card = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(10)
        .padding(18)
        .radius(20)
        .bg("#111113")
        .border(1, "#27272A")
        .width_full();

    let top = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .gap(10)
        .width_full();
    top.child(
        ui_text(
            &item.name,
            15,
            "#FAFAFA",
            "font-semibold tracking-tight",
        )
        .flex_grow(1.0),
    );
    top.child(ui_badge(
        &format!("v{}", item.version),
        true,
        "#A1A1AA",
        "#18181B",
        "#27272A",
    ));
    card.child(top);
    card.child(ui_text(&item.description, 11, "#A1A1AA", "leading-relaxed"));
    card.child(
        Element::new(ElementType::Div, None)
            .height(1)
            .bg("#1F1F23")
            .width_full(),
    );
    let bottom = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .width_full();
    bottom.child(ui_text("FACE / 安装表盘", 10, "#71717A", "font-medium").flex_grow(1.0));
    let label = if busy { "处理中…" } else { "安装" };
    let button = Element::new(ElementType::Button, Some(label))
        .on(ui::Event::Click, &format!("get:{index}"))
        .padding_top(9)
        .padding_bottom(9)
        .padding_left(18)
        .padding_right(18)
        .radius(10)
        .size(12)
        .prop("class", "font-semibold");
    bottom.child(if busy {
        button
            .bg("#18181B")
            .border(1, "#3F3F46")
            .text_color("#71717A")
    } else {
        button.bg("#FAFAFA").border(1, "#FAFAFA").text_color("#09090B")
    });
    card.child(bottom);
    card
}

fn official_manager_card() -> Element {
    let card = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(10)
        .padding(18)
        .radius(20)
        .bg("#111113")
        .border(1, "#27272A")
        .width_full();
    let top = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .gap(10)
        .width_full();
    top.child(
        ui_text(
            "Canopus 模块管理器",
            15,
            "#FAFAFA",
            "font-semibold tracking-tight",
        )
        .flex_grow(1.0),
    );
    top.child(ui_badge("官方", false, "#D4D4D8", "#18181B", "#3F3F46"));
    card.child(top);
    card.child(ui_text(
        "首次安装 AstroLink 前，需要先安装官方管理器。",
        11,
        "#A1A1AA",
        "leading-relaxed",
    ));
    card.child(
        Element::new(ElementType::Div, None)
            .height(1)
            .bg("#1F1F23")
            .width_full(),
    );

    let bottom = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .width_full();
    bottom.child(ui_text("OFFICIAL / 安装表盘", 10, "#71717A", "font-medium").flex_grow(1.0));
    bottom.child(
        Element::new(ElementType::Button, Some("前往下载"))
            .on(ui::Event::Click, "open:official_manager")
            .padding_top(9)
            .padding_bottom(9)
            .padding_left(16)
            .padding_right(16)
            .radius(10)
            .bg("#18181B")
            .border(1, "#3F3F46")
            .text_color("#FAFAFA")
            .size(12)
            .prop("class", "font-semibold"),
    );
    card.child(bottom);
    card
}

fn avatar_panel(state: &State) -> Element {
    let panel = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(12)
        .padding(18)
        .radius(20)
        .bg("#111113")
        .border(1, "#27272A")
        .width_full();
    let row = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .gap(14)
        .width_full();
    if let Some(uri) = &state.avatar_preview {
        // The host IMAGE renderer reads the URL from `content`, not from
        // a React `src` prop. Put the data URL in `content` and clip it in a
        // square rounded wrapper so mobile layouts cannot stretch it.
        let preview = Element::new(ElementType::Div, None)
            .flex()
            .align_center()
            .justify_center()
            .width(58)
            .height(58)
            .radius(29)
            .border(1, "#3F3F46")
            .bg("#18181B")
            .prop("class", "overflow-hidden");
        preview.child(
            Element::new(ElementType::Image, Some(uri.as_str()))
                .width(58)
                .height(58)
                .radius(29),
        );
        row.child(preview);
    } else {
        let placeholder = Element::new(ElementType::Div, None)
            .flex()
            .align_center()
            .justify_center()
            .width(58)
            .height(58)
            .radius(29)
            .bg("#18181B")
            .border(1, "#27272A");
        placeholder.child(ui_text("头像", 11, "#71717A", "font-medium"));
        row.child(placeholder);
    }
    let info = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(4)
        .flex_grow(1.0);
    info.child(ui_text(
        "我的头像",
        15,
        "#FAFAFA",
        "font-semibold tracking-tight",
    ));
    let status = if state.avatar_status.is_empty() {
        "选择图片并确认后，手环会自动进入头像同步页面。"
    } else {
        state.avatar_status.as_str()
    };
    let status_color = if state.avatar_error {
        "#FF453A"
    } else if state.avatar_status.contains("已发送") {
        "#30D158"
    } else {
        "#A1A1AA"
    };
    info.child(ui_text(
        status,
        11,
        status_color,
        "leading-relaxed",
    ));
    row.child(info);
    panel.child(row);
    let actions = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .justify_end()
        .gap(8)
        .width_full();
    let making_button = |label: &str, event_id: &str, primary: bool| {
        let button = Element::new(ElementType::Button, Some(label))
            .on(ui::Event::Click, event_id)
            .padding_top(9)
            .padding_bottom(9)
            .padding_left(14)
            .padding_right(14)
            .radius(10)
            .size(12)
            .prop("class", "font-semibold");
        if primary {
            button
                .bg("#FAFAFA")
                .border(1, "#FAFAFA")
                .text_color("#09090B")
        } else {
            button
                .bg("#18181B")
                .border(1, "#3F3F46")
                .text_color("#FAFAFA")
        }
    };
    if state.avatar_busy {
        actions.child(
            Element::new(ElementType::Button, Some("处理中…"))
                .padding_top(9)
                .padding_bottom(9)
                .padding_left(14)
                .padding_right(14)
                .radius(10)
                .size(12)
                .bg("#18181B")
                .border(1, "#3F3F46")
                .text_color("#71717A")
                .prop("class", "font-semibold"),
        );
    } else if state.avatar_pending.is_some() {
        actions.child(making_button("取消", "avatar:cancel", false).flex_grow(1.0));
        actions.child(making_button("确认上传", "avatar:confirm", true).flex_grow(1.0));
    } else {
        actions.child(making_button("选择头像", "avatar:choose", true));
    }
    panel.child(actions);
    if let Some(progress) = state.avatar_progress {
        let pct = (progress.clamp(0.0, 1.0) * 100.0).round() as u32;
        panel.child(
            Element::new(ElementType::Progress, None)
                .prop("value", &pct.to_string())
                .width_full(),
        );
    }
    panel
}

fn build_ui(state: &State, element_id: &str) {
    let root = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .align_center()
        .padding(24)
        .width_full();
    let content = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(16)
        .width_full()
        .max_width(600);

    let connected = !state.device_addr.is_empty();
    content.child(brand_header(connected));
    if !connected {
        content.child(offline_panel(&state.message));
        root.child(content);
        ui::render(element_id, root);
        return;
    }

    let hero = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(5)
        .width_full();
    hero.child(ui_text(
        "获取安装表盘",
        30,
        "#FAFAFA",
        "font-semibold tracking-tight",
    ));
    hero.child(ui_text("自动匹配手环与固件", 12, "#A1A1AA", "leading-relaxed"));
    content.child(hero);

    let device = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(10)
        .width_full();
    let device_section = ui_section("CURRENT DEVICE", "");
    device_section.child(refresh_button());
    device.child(device_section);
    let device_panel = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .align_center()
        .gap(10)
        .padding(18)
        .radius(20)
        .bg("#111113")
        .border(1, "#27272A")
        .width_full();
    device_panel.child(ui_dot(8, "#30D158"));
    let model_name = if state.model == Model::Unknown {
        state.device_name.clone()
    } else {
        state.model.label().to_string()
    };
    device_panel.child(
        ui_text(&model_name, 18, "#FAFAFA", "font-semibold tracking-tight").flex_grow(1.0),
    );
    let firmware_label = if state.firmware.is_empty() {
        "读取固件中…".to_string()
    } else {
        format!("固件 {}", state.firmware)
    };
    device_panel.child(ui_badge(
        &firmware_label,
        !state.firmware.is_empty(),
        if state.firmware.is_empty() { "#71717A" } else { "#D4D4D8" },
        "#18181B",
        "#27272A",
    ));
    device.child(device_panel);
    content.child(device);

    let avatar = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(10)
        .width_full();
    avatar.child(ui_section("RINGCHAT AVATAR", ""));
    avatar.child(avatar_panel(state));
    content.child(avatar);

    if let Some(progress) = state.progress {
        let pct = (progress.clamp(0.0, 1.0) * 100.0).round() as u32;
        let label = if state.progress_label.is_empty() {
            "安装进度"
        } else {
            state.progress_label.as_str()
        };
        content.child(progress_card(label, pct));
    }
    if !state.message.is_empty() {
        content.child(notice_card(&state.message));
    }

    let matched = state
        .items
        .iter()
        .filter(|item| item.matches(state.model))
        .count();
    let official = state.model != Model::Band9 && state.model != Model::Unknown;
    if matched == 0 && !official && state.loaded {
        let empty = Element::new(ElementType::Div, None)
            .flex()
            .flex_direction(FlexDirection::Column)
            .align_center()
            .gap(6)
            .padding_top(24)
            .padding_bottom(24)
            .padding_left(20)
            .padding_right(20)
            .radius(20)
            .bg("#111113")
            .border(1, "#27272A")
            .width_full();
        empty.child(ui_text("暂无可用资源", 16, "#FAFAFA", "font-semibold"));
        empty.child(ui_text(
            "请确认机型与固件版本后重试。",
            12,
            "#A1A1AA",
            "text-center",
        ));
        content.child(empty);
    }

    if matched + usize::from(official) > 0 {
        content.child(ui_section(
            "INSTALL OPTIONS",
            &format!("{} 项", matched + usize::from(official)),
        ));
    }
    for (index, item) in state.items.iter().enumerate() {
        if item.matches(state.model) {
            content.child(card(
                index,
                item,
                state.busy == index + 1 || state.installing,
            ));
        }
    }
    if official {
        content.child(official_manager_card());
    }

    root.child(content);
    ui::render(element_id, root);
}

async fn render_current() {
    let (element_id, snapshot) = with_state(|state| (state.element_id.clone(), state.clone()));
    if let Some(id) = element_id {
        build_ui(&snapshot, &id);
    }
}

async fn probe_device_identity() {
    let addr = with_state(|state| {
        if state.probing || state.device_addr.is_empty() {
            return String::new();
        }
        state.probing = true;
        state.device_addr.clone()
    });
    if addr.is_empty() {
        return;
    }
    let answer = query_device_identity(&addr).await;
    let changed = with_state(move |state| {
        if state.device_addr != addr {
            // 设备已经换了：旧设备的响应不能写进新设备的 state（refresh 已重置 probing）。
            return false;
        }
        state.probing = false;
        let Some((model, firmware)) = answer else {
            return false;
        };
        let mut changed = false;
        let detected = refine_model(state.model, &model);
        if detected != Model::Unknown && detected != state.model {
            state.model = detected;
            changed = true;
        }
        if !firmware.is_empty() && state.firmware != firmware {
            state.firmware = firmware;
            changed = true;
        }
        changed
    });
    if changed {
        render_current().await;
    }
}

struct Component;

impl lifecycle::Guest for Component {
    async fn on_load() {
        let connected = refresh_device().await;
        // on_load may run just before the host's connected-device list catches up;
        // poll until the device appears instead of requiring a manual reopen.
        timer::set_interval(1000, "astrolink-refresh");
        if connected {
            // 先把探针放出去，再拉在线源：index HTTP 慢不应拖住固件读取。
            wit_bindgen::spawn(async move { probe_device_identity().await; });
            refresh_index().await;
            render_current().await;
        }
        println!("环聊同步器已加载");
    }
}

impl event::Guest for Component {
    async fn on_event(event_type: event::EventType, event_payload: String) -> String {
        if let event::EventType::DeviceAction = event_type {
            // 断开、重连、换手环都会改变 device_addr / firmware；以前只处理
            // Timer/PluginMessage/InterconnectMessage，固件读到一次后就不再刷新。
            with_state(|state| {
                state.device_addr.clear();
                state.model = Model::Unknown;
                state.firmware.clear();
                state.probing = false;
            });
            wit_bindgen::spawn(async {
                refresh().await;
                probe_device_identity().await;
                render_current().await;
            });
            return String::new();
        }
        if let event::EventType::Timer = event_type {
            if event_payload.contains("astrolink-refresh") {
                let (waiting, need_probe, avatar_timed_out, avatar_fallback_send, avatar_resend, avatar_finished) = with_state(|state| {
                    state.timer_ticks = state.timer_ticks.wrapping_add(1);
                    let need_probe = !state.device_addr.is_empty()
                        && state.firmware.is_empty()
                        && !state.probing
                        && state.timer_ticks % 3 == 0;
                    let waiting = state.device_addr.is_empty() || state.model == Model::Unknown;
                    let avatar_timed_out = state.avatar_busy
                        && state.avatar_waiting_ready
                        && state
                            .timer_ticks
                            .wrapping_sub(state.avatar_wait_started)
                            >= 15;
                    let mut avatar_fallback_send = false;
                    let mut avatar_finished = false;
                    if avatar_timed_out {
                        state.avatar_waiting_ready = false;
                        state.avatar_busy = false;
                        state.avatar_progress = None;
                        reset_avatar_outbox(state);
                        state.avatar_status =
                            "等待手环同步页面响应超时，请确认手环亮屏并打开环聊后重试。"
                                .to_string();
                        state.avatar_error = true;
                    } else if state.avatar_busy
                        && state.avatar_waiting_ready
                        && state
                            .timer_ticks
                            .wrapping_sub(state.avatar_wait_started)
                            >= 3
                    {
                        // launch-qa returning Ok only means the packet was queued.
                        // If the quickapp did not report ready yet, still send the
                        // header: the app-level receiver will route to the sync page.
                        state.avatar_waiting_ready = false;
                        state.avatar_status = "同步页面暂未响应，正在直接发送头像…".to_string();
                        avatar_fallback_send = true;
                    }
                    let mut avatar_resend = false;
                    if state.avatar_busy
                        && state.avatar_waiting_ack
                        && state.timer_ticks.wrapping_sub(state.avatar_last_sent_tick) >= 1
                    {
                        if state.avatar_retry_count >= 1 {
                            // Some phone AB builds accept quickapp -> plugin
                            // messages without forwarding them. Do not block
                            // forever on ACK: after one resend advance to the
                            // next evenly-paced message. RingChat's receiver
                            // is idempotent, so a late ACK is still harmless.
                            state.avatar_waiting_ack = false;
                            state.avatar_retry_count = 0;
                            let next = state.avatar_queue_index + 1;
                            if next >= state.avatar_queue.len() {
                                state.avatar_busy = false;
                                state.avatar_progress = None;
                                state.avatar_pending = None;
                                state.avatar_status =
                                    "头像已发送，请在手环同步页面查看结果。".to_string();
                                state.avatar_error = false;
                                avatar_finished = true;
                                reset_avatar_outbox(state);
                            } else {
                                state.avatar_queue_index = next;
                                avatar_resend = true;
                            }
                        } else {
                            state.avatar_waiting_ack = false;
                            state.avatar_retry_count = state.avatar_retry_count.saturating_add(1);
                            avatar_resend = true;
                        }
                    }
                    (waiting, need_probe, avatar_timed_out, avatar_fallback_send, avatar_resend, avatar_finished)
                });
                if waiting {
                    refresh().await;
                }
                if need_probe {
                    // 上面的 refresh 可能已经把固件读回来了（或已有在途探针）。
                    if with_state(|state| {
                        !state.device_addr.is_empty() && state.firmware.is_empty() && !state.probing
                    }) {
                        probe_device_identity().await;
                    }
                }
                if avatar_timed_out || avatar_finished || (waiting && !need_probe) {
                    render_current().await;
                }
                if avatar_fallback_send {
                    wit_bindgen::spawn(async {
                        send_pending_avatar().await;
                    });
                }
                if avatar_resend {
                    wit_bindgen::spawn(async {
                        pump_avatar_outbox().await;
                    });
                }
            }
            return String::new();
        }
        if let event::EventType::PluginMessage = event_type {
            if let Some(progress) = parse_progress_event(&event_payload) {
                let active = with_state(|state| {
                    if state.installing && state.progress.is_some() {
                        state.progress = Some(progress);
                        true
                    } else {
                        false
                    }
                });
                if active {
                    render_current().await;
                }
            }
        }
        if let event::EventType::InterconnectMessage = event_type {
            match parse_avatar_control(&event_payload) {
                Some((kind, _, _)) if kind == "ready" => {
                    println!("头像同步页面已就绪");
                    let start = with_state(|state| {
                        if state.avatar_busy
                            && state.avatar_waiting_ready
                            && state.avatar_pending.is_some()
                        {
                            state.avatar_waiting_ready = false;
                            true
                        } else {
                            false
                        }
                    });
                    if start {
                        wit_bindgen::spawn(async {
                            send_pending_avatar().await;
                        });
                    }
                }
                Some((kind, n, id)) if kind == "ack" => {
                    let outcome = with_state(|state| {
                        if !state.avatar_busy || !state.avatar_waiting_ack {
                            return 0;
                        }
                        if n < 0 || n as usize != state.avatar_queue_index {
                            return 0;
                        }
                        if id != state.avatar_transfer_id {
                            return 0;
                        }
                        state.avatar_waiting_ack = false;
                        state.avatar_retry_count = 0;
                        state.avatar_queue_index += 1;
                        if state.avatar_queue_index >= state.avatar_queue.len() {
                            state.avatar_busy = false;
                            state.avatar_waiting_ready = false;
                            state.avatar_progress = None;
                            state.avatar_pending = None;
                            state.avatar_status =
                                "头像已发送，请在手环同步页面查看结果。".to_string();
                            state.avatar_error = false;
                            reset_avatar_outbox(state);
                            2
                        } else {
                            1
                        }
                    });
                    if outcome == 2 {
                        render_current().await;
                    } else if outcome == 1 {
                        wit_bindgen::spawn(async {
                            pump_avatar_outbox().await;
                        });
                    }
                }
                Some((kind, _, _)) if kind == "cancel" => {
                    let changed = with_state(|state| {
                        if state.avatar_busy && state.avatar_waiting_ready {
                            state.avatar_waiting_ready = false;
                            state.avatar_busy = false;
                            state.avatar_progress = None;
                            reset_avatar_outbox(state);
                            state.avatar_status = "已取消同步，可重新确认上传。".to_string();
                            state.avatar_error = false;
                            true
                        } else {
                            false
                        }
                    });
                    if changed {
                        render_current().await;
                    }
                }
                _ => {}
            }
        }
        String::new()
    }

    async fn on_ui_event(
        event_id: String,
        _event: ui::Event,
        _event_payload: String,
    ) -> String {
        if event_id == "refresh" {
            wit_bindgen::spawn(async {
                manual_refresh().await;
            });
        } else if event_id == "open:official_manager" {
            dialog::open_url(OFFICIAL_MANAGER_URL);
            with_state(|state| state.message = "已打开官方下载页".to_string());
            render_current().await;
        } else if event_id == "avatar:choose" {
            wit_bindgen::spawn(async {
                choose_avatar().await;
            });
        } else if event_id == "avatar:cancel" {
            cancel_pending_avatar();
            render_current().await;
        } else if event_id == "avatar:confirm" {
            wit_bindgen::spawn(async {
                confirm_avatar_upload().await;
            });
        } else if let Some(rest) = event_id.strip_prefix("get:") {
            if let Ok(index) = rest.parse::<usize>() {
                wit_bindgen::spawn(async move {
                    install(index).await;
                });
            }
        }
        String::new()
    }

    async fn on_ui_render(element_id: String) {
        with_state(|state| state.element_id = Some(element_id));
        render_current().await;
    }

    async fn on_card_render(card_id: String) {
        let text = with_state(|state| {
            if state.items.is_empty() {
                "环聊同步器".to_string()
            } else {
                format!("{} 项可用", state.items.iter().filter(|item| item.matches(state.model)).count())
            }
        });
        ui::render_to_text_card(&card_id, &text);
    }
}

export!(Component);
