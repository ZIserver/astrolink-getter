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
use astrobox::psys_host_v4::{device, dialog, timer, transport, watchface};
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
const UA: &str = "AstroLink-Companion/0.1.15";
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
    timer_ticks: u32,
    loaded: bool,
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

async fn refresh() {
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
    if !connected {
        return;
    }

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

async fn upload_avatar() {
    let (addr, occupied) = with_state(|state| {
        (
            state.device_addr.clone(),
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
    if addr.is_empty() {
        with_state(|state| {
            state.avatar_status = "请先在 AstroBox 连接手环".to_string();
            state.avatar_error = true;
        });
        render_current().await;
        return;
    }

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
            with_state(|state| {
                state.avatar_status = if canceled {
                    "已取消选择头像".to_string()
                } else {
                    format!("选择图片失败：{error}")
                };
                state.avatar_error = !canceled;
            });
            render_current().await;
            return;
        }
    };
    if picked.data.is_empty() {
        with_state(|state| {
            state.avatar_status = "未选择头像".to_string();
            state.avatar_error = false;
        });
        render_current().await;
        return;
    }

    with_state(|state| {
        state.avatar_busy = true;
        state.avatar_progress = Some(0.0);
        state.avatar_status = format!("正在处理 {}…", picked.name);
        state.avatar_error = false;
    });
    render_current().await;

    let jpeg = match prepare_avatar_jpeg(&picked.data) {
        Ok(jpeg) => jpeg,
        Err(error) => {
            with_state(|state| {
                state.avatar_busy = false;
                state.avatar_progress = None;
                state.avatar_status = error;
                state.avatar_error = true;
            });
            render_current().await;
            return;
        }
    };
    let messages = match avatar_messages(&jpeg) {
        Ok(messages) => messages,
        Err(error) => {
            with_state(|state| {
                state.avatar_busy = false;
                state.avatar_progress = None;
                state.avatar_status = error;
                state.avatar_error = true;
            });
            render_current().await;
            return;
        }
    };
    let preview = format!("data:image/jpeg;base64,{}", BASE64.encode(&jpeg));
    let total = messages.len();
    with_state(|state| {
        state.avatar_preview = Some(preview);
        state.avatar_progress = Some(0.04);
        state.avatar_status = format!("正在发送头像，共 {total} 段…");
    });
    render_current().await;

    for (index, message) in messages.into_iter().enumerate() {
        if let Err(error) =
            interconnect::send_qaic_message(addr.clone(), RINGCHAT_PACKAGE.to_string(), message)
                .await
        {
            with_state(|state| {
                state.avatar_busy = false;
                state.avatar_progress = None;
                state.avatar_status =
                    format!("发送失败：{error}。请先在环间交流打开应用后重试。");
                state.avatar_error = true;
            });
            render_current().await;
            return;
        }
        let progress = 0.04 + 0.96 * ((index + 1) as f32 / total as f32);
        with_state(|state| state.avatar_progress = Some(progress));
        render_current().await;
    }

    with_state(|state| {
        state.avatar_busy = false;
        state.avatar_progress = None;
        state.avatar_status = "头像已发送，请在环间交流中查看。".to_string();
        state.avatar_error = false;
    });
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
        "环间交流配套插件",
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
        row.child(
            Element::new(ElementType::Image, None)
                .width(58)
                .height(58)
                .radius(29)
                .border(1, "#3F3F46")
                .bg("#18181B")
                .prop("src", uri.as_str()),
        );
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
        "在环间交流打开后，从手机选择图片上传。"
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
    let label = if state.avatar_busy {
        "发送中…"
    } else {
        "选择头像"
    };
    let button = Element::new(ElementType::Button, Some(label))
        .on(ui::Event::Click, "avatar:upload")
        .padding_top(9)
        .padding_bottom(9)
        .padding_left(16)
        .padding_right(16)
        .radius(10)
        .size(12)
        .prop("class", "font-semibold");
    row.child(if state.avatar_busy {
        button
            .bg("#18181B")
            .border(1, "#3F3F46")
            .text_color("#71717A")
    } else {
        button.bg("#FAFAFA").border(1, "#FAFAFA").text_color("#09090B")
    });
    panel.child(row);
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
    device.child(ui_section("CURRENT DEVICE", ""));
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
    let addr = with_state(|state| state.device_addr.clone());
    if addr.is_empty() {
        return;
    }
    if let Some((model, firmware)) = query_device_identity(&addr).await {
        with_state(|state| {
            let detected = refine_model(state.model, &model);
            if detected != Model::Unknown {
                state.model = detected;
            }
            if !firmware.is_empty() {
                state.firmware = firmware;
            }
        });
        render_current().await;
    }
}

struct Component;

impl lifecycle::Guest for Component {
    async fn on_load() {
        refresh().await;
        // on_load may run just before the host's connected-device list catches up;
        // poll until the device appears instead of requiring a manual reopen.
        timer::set_interval(1000, "astrolink-refresh");
        let addr = with_state(|state| state.device_addr.clone());
        if !addr.is_empty() {
            wit_bindgen::spawn(async move { probe_device_identity().await; });
        }
        println!("环间交流配套插件已加载");
    }
}

impl event::Guest for Component {
    async fn on_event(event_type: event::EventType, event_payload: String) -> String {
        if let event::EventType::Timer = event_type {
            if event_payload.contains("astrolink-refresh") {
                let (waiting, need_probe) = with_state(|state| {
                    state.timer_ticks = state.timer_ticks.wrapping_add(1);
                    let need_probe = !state.device_addr.is_empty()
                        && state.firmware.is_empty()
                        && state.timer_ticks % 3 == 0;
                    let waiting = state.device_addr.is_empty() || state.model == Model::Unknown;
                    (waiting, need_probe)
                });
                if waiting {
                    refresh().await;
                }
                if need_probe {
                    probe_device_identity().await;
                }
                if waiting && !need_probe {
                    render_current().await;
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
        String::new()
    }

    async fn on_ui_event(
        event_id: String,
        _event: ui::Event,
        _event_payload: String,
    ) -> String {
        if event_id == "refresh" {
            wit_bindgen::spawn(async {
                refresh().await;
                render_current().await;
            });
        } else if event_id == "open:official_manager" {
            dialog::open_url(OFFICIAL_MANAGER_URL);
            with_state(|state| state.message = "已打开官方下载页".to_string());
            render_current().await;
        } else if event_id == "avatar:upload" {
            wit_bindgen::spawn(async {
                upload_avatar().await;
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
                "环间交流配套插件".to_string()
            } else {
                format!("{} 项可用", state.items.iter().filter(|item| item.matches(state.model)).count())
            }
        });
        ui::render_to_text_card(&card_id, &text);
    }
}

export!(Component);
