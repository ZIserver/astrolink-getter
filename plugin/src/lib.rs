//! AstroLink 获取器 — AstroBox API Level 4 插件（Rust 组件）
//!
//! V5 UI: 白卡片、透明底。按设备机型匹配 AstroLink 版本；
//! `canopus_manager` 仅对小米手环 9 / NFC 提供魔改安装表盘。

wit_bindgen::generate!({
    path: "wit",
    world: "psys-world-v4",
    generate_all,
});

use std::sync::Mutex;

use astrobox::psys_host_v4::{device, dialog, queue, timer, transport, watchface};
use astrobox::psys_host_v4::queue::{InstallSource, InstallTask, ResourceType};
use astrobox::psys_host_v4::ui::{self, Element, ElementType, FlexDirection};
use exports::astrobox::psys_plugin_v4::{event, lifecycle};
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
const UA: &str = "Canopus-AstroLink-Getter/0.1.9";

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
}

#[derive(Clone)]
struct Item {
    id: String,
    name: String,
    kind: String,
    description: String,
    version: String,
    version_code: u64,
    file: String,
    size: u64,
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
    manager_installed: Option<bool>,
    message: String,
    busy: usize,
    progress: Option<f32>,
    progress_label: String,
    pending_face_id: Option<String>,
    pending_face_kind: u8,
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
            version_code: item.get("versionCode").and_then(|v| v.as_u64()).unwrap_or(0),
            file: text("file"),
            size: item.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
            faces,
            models,
        });
    }
    Ok(items)
}

async fn refresh() {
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

    let devices = device::get_connected_device_list().await;
    let (device_name, device_addr) = match devices.first() {
        Some(first) => (first.name.clone(), first.addr.clone()),
        None => ("未连接设备".to_string(), String::new()),
    };
    let model = detect_model(&device_name);

    // Publish the device list first: any watchface/transport permission prompt must
    // not leave the UI stuck on "未连接设备".
    with_state(|state| {
        if let Some(items) = fetched {
            state.items = items;
            state.message.clear();
        } else if state.items.is_empty() {
            state.message = format!("拉取在线源失败：{error}");
        }
        state.device_name = device_name;
        state.device_addr = device_addr;
        state.model = model;
        state.manager_installed = None;
        state.loaded = true;
    });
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
        with_state(|state| {
            state.message = if firmware.is_empty() {
                "正在读取手环固件版本，请稍后重试".to_string()
            } else {
                format!("暂无适配固件 {firmware} 的安装表盘")
            };
        });
        render_current().await;
        return;
    }

    with_state(|state| {
        state.busy = index + 1;
        state.message = format!("正在下载 {} 的安装表盘…", item.name);
        state.progress = None;
        state.progress_label.clear();
    });
    render_current().await;

    let mut downloaded = None;
    let mut last_error = String::new();
    let download_file = if let Some(face) = &selected_face {
        face.file.as_str()
    } else {
        item.file.as_str()
    };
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
    let mut queued_face: Option<(String, u8)> = None;
    let result = match downloaded {
        None => Err(format!("下载失败：{last_error}")),
        Some(bytes) => {
            if let Some(face) = &selected_face {
                if face.size > 0 && bytes.len() as u64 != face.size {
                    with_state(|state| {
                        state.busy = 0;
                        state.message = format!(
                            "安装表盘大小不匹配：{} != {}",
                            bytes.len(),
                            face.size
                        );
                    });
                    render_current().await;
                    return;
                }
            }
            if item.kind == "canopus" && selected_face.is_none() {
                Err(format!(
                    "暂无适配固件 {} 的安装表盘",
                    firmware
                ))
            } else {
            let description = format!(
                "{} · {} · {} · {}",
                item.version, item.version_code, item.kind, item.size
            );
            let (watchface_id, face_kind) = if item.kind == "canopus" {
                (Some(ASTROLINK_FACE_ID.to_string()), 2u8)
            } else if item.id == MANAGER_ID {
                (Some(MANAGER_ID.to_string()), 1u8)
            } else {
                (None, 0u8)
            };
            let task = InstallTask {
                name: item.name.clone(),
                description: Some(description),
                icon: None,
                device_addr: addr,
                res_type: ResourceType::Watchface,
                source: InstallSource::Bytes(bytes),
                watchface_id: watchface_id.clone(),
            };
            let enqueue_result = queue::enqueue_install(task).await;
            match enqueue_result {
                Ok(task_id) => {
                    queued_face = watchface_id.map(|id| (id, face_kind));
                    Ok(format!("已加入安装队列：{task_id}"))
                }
                Err(error) => Err(format!("入队失败：{error}")),
            }
            }
        }
    };

    with_state(|state| {
        state.busy = 0;
        match result {
            Ok(message) => {
                state.message = message;
                if let Some((face_id, face_kind)) = queued_face {
                    state.progress = Some(0.0);
                    state.progress_label = if face_kind == 2 {
                        "等待安装 AstroLink 安装表盘".to_string()
                    } else {
                        "等待安装 Canopus 安装表盘".to_string()
                    };
                    state.pending_face_id = Some(face_id);
                    state.pending_face_kind = face_kind;
                }
            }
            Err(error) => {
                state.message = error;
                state.progress = None;
                state.progress_label.clear();
            }
        }
    });
    render_current().await;
}

/// queue.task 的插件消息里，`progress` 可能出现在外层 JSON 或转义后的内层
/// payload 字符串里，所以按文本扫数字比反序列化更稳妥。
fn parse_progress(payload: &str) -> Option<f32> {
    let bytes = payload.as_bytes();
    let mut cursor = 0;
    while let Some(rel) = payload[cursor..].find("progress") {
        let mut i = cursor + rel + "progress".len();
        while i < bytes.len() && matches!(bytes[i], b'\\' | b'"' | b' ') {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b':' {
            i += 1;
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'-' | b'+' | b'e' | b'E'))
            {
                i += 1;
            }
            if let Ok(value) = payload[start..i].parse::<f32>() {
                if value.is_finite() {
                    return Some(value.clamp(0.0, 1.0));
                }
            }
        }
        cursor += rel + "progress".len();
    }
    None
}

/// queue.task 成功表示安装表盘已经上传完。此时表盘已在手环上，切到它让
/// 用户点 Run；v4 WIT 没有删除已安装 watchface 的接口，所以无法自动卸载。
async fn after_install_success() {
    let (addr, face_id, face_kind) = with_state(|state| {
        (
            state.device_addr.clone(),
            state.pending_face_id.clone(),
            state.pending_face_kind,
        )
    });
    let Some(face_id) = face_id else { return; };
    let final_message: String;
    match watchface::get_watchface_list(addr.clone()).await {
        Ok(list) if list.iter().any(|face| face.id == face_id) => {
            match watchface::set_current_watchface(addr.clone(), face_id.clone()).await {
                Ok(_) if face_kind == 2 => {
                    final_message = "AstroLink 安装表盘已安装并已切换。请在表盘点「Run」；完成后请前往 Canopus 管理器启用并重启手环。".to_string();
                }
                Ok(_) => {
                    final_message = "Canopus 安装表盘已安装并已切换，请在表盘点「Run」。".to_string();
                }
                Err(error) => {
                    final_message = format!("安装成功，但切换安装表盘失败：{error}。请手动切换到安装表盘点「Run」。");
                }
            }
        }
        Ok(_) => {
            final_message = "安装任务已成功，但表盘列表还未出现安装表盘，请刷新后查看。".to_string();
        }
        Err(error) => {
            final_message = format!("安装任务已成功，但读取表盘列表失败：{error}。");
        }
    }
    with_state(|state| {
        state.progress = Some(1.0);
        state.progress_label.clear();
        state.message = final_message;
        state.pending_face_id = None;
        state.pending_face_kind = 0;
    });
    render_current().await;
}

async fn install(index: usize) {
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
                    state.message = "未安装 Canopus 安装表盘，正在自动下载魔改版…".to_string()
                });
                let manager_index = with_state(|state| {
                    state.items.iter().position(|candidate| candidate.id == MANAGER_ID)
                });
                if let Some(manager_index) = manager_index {
                    perform_install(manager_index).await;
                } else {
                    with_state(|state| state.message = "在线源缺少 Canopus 安装表盘".to_string());
                    render_current().await;
                }
                return;
            }
            Ok(_) => {
                dialog::open_url(OFFICIAL_MANAGER_URL);
                with_state(|state| {
                    state.message = "未安装 Canopus 安装表盘，已打开官方安装页面".to_string()
                });
                render_current().await;
                return;
            }
            Err(error) => {
                with_state(|state| state.message = format!("检查已安装表盘失败：{error}"));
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

fn card(index: usize, item: &Item, busy: bool) -> Element {
    let card = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(7)
        .padding(12)
        .radius(13)
        .bg("#ffffff")
        .width_full();

    let top = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .gap(8)
        .width_full();
    top.child(text_element(&item.name, 14, "#172019").flex_grow(1.0));
    top.child(text_element(&format!("v{} · {}", item.version, item.version_code), 10, "#707b73"));
    card.child(top);
    card.child(text_element(&item.description, 11, "#6a776e"));
    let bottom = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .width_full();
    bottom.child(text_element(
        &format!("{} · {} B", item.kind, item.size),
        10,
        "#87938a",
    ).flex_grow(1.0));
    let label = if busy { "下载中…" } else { "获取" };
    bottom.child(
        Element::new(ElementType::Button, Some(label))
            .on(ui::Event::Click, &format!("get:{index}"))
            .padding(7)
            .radius(7)
            .bg("#19724a")
            .text_color("#ffffff")
            .size(11),
    );
    card.child(bottom);
    card
}

fn official_manager_card() -> Element {
    let card = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(7)
        .padding(12)
        .radius(13)
        .bg("#ffffff")
        .width_full();
    card.child(text_element("Canopus 模块管理器（官方）", 14, "#172019"));
    card.child(text_element("非小米手环 9 系列请先安装官方 Canopus 安装表盘。", 11, "#6a776e"));

    let bottom = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .width_full();
    bottom.child(text_element("watchface · 官方源", 10, "#87938a").flex_grow(1.0));
    bottom.child(
        Element::new(ElementType::Button, Some("前往安装"))
            .on(ui::Event::Click, "open:official_manager")
            .padding(7)
            .radius(7)
            .bg("#19724a")
            .text_color("#ffffff")
            .size(11),
    );
    card.child(bottom);
    card
}

fn build_ui(state: &State, element_id: &str) {
    let root = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .align_center()
        .padding(16)
        .width_full();
    let content = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Column)
        .gap(9)
        .width_full()
        .max_width(640);

    let head = Element::new(ElementType::Div, None)
        .flex()
        .flex_direction(FlexDirection::Row)
        .width_full();
    head.child(text_element("在线获取", 18, "#F5F7F5").flex_grow(1.0));
    head.child(text_element("AstroBox 插件", 10, "#9AA69E"));
    content.child(head);

    let online = if state.device_addr.is_empty() {
        format!("● {}", state.device_name)
    } else if !state.firmware.is_empty() {
        format!(
            "● 已连接 {} · {} · 固件 {}",
            state.device_name,
            state.model.label(),
            state.firmware
        )
    } else {
        format!("● 已连接 {} · {}", state.device_name, state.model.label())
    };
    content.child(text_element(&online, 11, "#96A89D"));

    let mut shown = 0usize;
    for (index, item) in state.items.iter().enumerate() {
        if item.matches(state.model) {
            content.child(card(index, item, state.busy == index + 1));
            shown += 1;
        }
    }
    if state.model != Model::Band9 && state.model != Model::Unknown {
        content.child(official_manager_card());
    }

    if let Some(progress) = state.progress {
        let pct = (progress.clamp(0.0, 1.0) * 100.0).round() as u32;
        let label = if state.progress_label.is_empty() {
            "安装表盘下载进度".to_string()
        } else {
            state.progress_label.clone()
        };
        let bar = Element::new(ElementType::Div, None)
            .flex()
            .flex_direction(FlexDirection::Column)
            .gap(5)
            .padding(10)
            .radius(10)
            .bg("#ffffff")
            .width_full();
        bar.child(text_element(&format!("{label}  {pct}%"), 11, "#172019"));
        bar.child(
            Element::new(ElementType::Progress, None)
                .prop("value", &pct.to_string())
                .width_full(),
        );
        content.child(bar);
    }

    if !state.message.is_empty() {
        content.child(text_element(&state.message, 11, "#6FE3A6"));
    }
    if state.loaded && shown == 0 && state.model == Model::Unknown {
        content.child(text_element("无法识别机型：设备名中需要包含 9 / 9 Pro / 10 / 10 Pro / 11。", 11, "#98A69C"));
    } else if state.loaded && shown == 0 && state.message.is_empty() {
        content.child(text_element("当前机型没有可用资源", 11, "#98A69C"));
    }
    content.child(text_element(
        "源：ZIserver/astrolink-getter/index.json · Canopus 魔改",
        10,
        "#98A69C",
    ));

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
        println!("AstroLink 获取器已加载");
    }
}

impl event::Guest for Component {
    async fn on_event(event_type: event::EventType, event_payload: String) -> String {
        if let event::EventType::Timer = event_type {
            if event_payload.contains("astrolink-refresh") {
                let (waiting, need_probe) = with_state(|state| {
                    (
                        state.device_addr.is_empty()
                            || state.model == Model::Unknown
                            || state.firmware.is_empty(),
                        !state.device_addr.is_empty() && state.firmware.is_empty(),
                    )
                });
                if waiting {
                    refresh().await;
                }
                if need_probe {
                    probe_device_identity().await;
                }
                if waiting {
                    render_current().await;
                }
            }
            return String::new();
        }
        if let event::EventType::PluginMessage = event_type {
            if event_payload.contains("queue.task") {
                let watching = with_state(|state| state.pending_face_id.is_some());
                if !watching {
                    return String::new();
                }
                let progress = parse_progress(&event_payload);
                let succeeded = event_payload.contains("succeeded");
                let failed = event_payload.contains("failed")
                    || event_payload.contains("canceled");
                with_state(|state| {
                    if let Some(progress) = progress {
                        state.progress = Some(progress);
                    }
                    if failed {
                        state.message = "安装表盘失败，请重试".to_string();
                        state.progress = None;
                        state.progress_label.clear();
                        state.pending_face_id = None;
                        state.pending_face_kind = 0;
                    } else if !succeeded && state.progress.is_some() {
                        state.message = format!(
                            "正在安装表盘：{}%",
                            (state.progress.unwrap_or(0.0) * 100.0).round() as u32
                        );
                    }
                });
                if succeeded {
                    after_install_success().await;
                } else {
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
            with_state(|state| state.message = "已打开官方 Canopus 安装页面".to_string());
            render_current().await;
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
                "AstroLink 获取器".to_string()
            } else {
                format!("{} 项在线资源", state.items.iter().filter(|item| item.matches(state.model)).count())
            }
        });
        ui::render_to_text_card(&card_id, &text);
    }
}

export!(Component);
