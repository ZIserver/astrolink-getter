//! AstroLink 获取器 — AstroBox API Level 4 插件（Rust 组件）
//!
//! V5 UI: 白卡片、透明底。在线读 ZIserver/astrolink-getter/index.json，
//! 下载 Canopus 魔改的 Canopus 模块管理器 / AstroLink .face 并交给安装队列。

wit_bindgen::generate!({
    path: "wit",
    world: "psys-world-v4",
    generate_all,
});

use std::sync::Mutex;

use astrobox::psys_host_v4::device;
use astrobox::psys_host_v4::queue::{self, InstallSource, InstallTask, ResourceType};
use astrobox::psys_host_v4::ui::{self, Element, ElementType, FlexDirection};
use exports::astrobox::psys_plugin_v4::{event, lifecycle};
use waki::{Client, Method};

const INDEX_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/index.json",
    "https://ziserver.github.io/astrolink-getter/index.json",
];
const FILE_BASE: &str = "https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/";
const UA: &str = "Canopus-AstroLink-Getter/0.1.0";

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
}

#[derive(Clone, Default)]
struct State {
    element_id: Option<String>,
    items: Vec<Item>,
    device_name: String,
    device_addr: String,
    message: String,
    busy: usize,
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
        items.push(Item {
            id: text("id"),
            name: text("name"),
            kind: text("type"),
            description: text("description"),
            version: text("version"),
            version_code: item.get("versionCode").and_then(|v| v.as_u64()).unwrap_or(0),
            file: text("file"),
            size: item.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
        });
    }
    Ok(items)
}

async fn refresh() {
    let mut fetched: Option<Vec<Item>> = None;
    let mut error = String::new();
    for url in INDEX_URLS {
        match http_get(url) {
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

    with_state(|state| {
        if let Some(items) = fetched {
            state.items = items;
            state.message.clear();
        } else if state.items.is_empty() {
            state.message = format!("拉取在线源失败：{error}");
        }
        state.device_name = device_name;
        state.device_addr = device_addr;
        state.loaded = true;
    });
}

async fn install(index: usize) {
    let (item, addr) = with_state(|state| {
        let Some(item) = state.items.get(index).cloned() else {
            return (None, String::new());
        };
        (Some(item), state.device_addr.clone())
    });
    let Some(item) = item else { return; };
    if addr.is_empty() {
        with_state(|state| state.message = "请先在 AstroBox 连接手环".to_string());
        render_current().await;
        return;
    }

    with_state(|state| {
        state.busy = index + 1;
        state.message = format!("正在下载 {}…", item.name);
    });
    render_current().await;

    let url = format!("{FILE_BASE}{}", item.file);
    let result = match http_get(&url) {
        Err(error) => Err(format!("下载失败：{error}")),
        Ok(bytes) => {
            if bytes.is_empty() {
                Err("下载内容为空".to_string())
            } else {
                let task = InstallTask {
                    name: item.name.clone(),
                    description: Some(format!(
                        "{} · {} · {} · {}",
                        item.version, item.version_code, item.kind, item.size
                    )),
                    icon: None,
                    device_addr: addr,
                    res_type: ResourceType::Watchface,
                    source: InstallSource::Bytes(bytes),
                    watchface_id: None,
                };
                match queue::enqueue_install(task).await {
                    Ok(task_id) => Ok(format!("已加入安装队列：{task_id}")),
                    Err(error) => Err(format!("入队失败：{error}")),
                }
            }
        }
    };

    with_state(|state| {
        state.busy = 0;
        state.message = match result {
            Ok(message) => message,
            Err(error) => error,
        };
    });
    render_current().await;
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
    } else {
        format!("● 已连接 {} · {}", state.device_name, state.device_addr)
    };
    content.child(text_element(&online, 11, "#96A89D"));

    for (index, item) in state.items.iter().enumerate() {
        content.child(card(index, item, state.busy == index + 1));
    }

    if !state.message.is_empty() {
        content.child(text_element(&state.message, 11, "#6FE3A6"));
    }
    if state.loaded && state.items.is_empty() && state.message.is_empty() {
        content.child(text_element("在线源没有资源", 11, "#98A69C"));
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

struct Component;

impl lifecycle::Guest for Component {
    async fn on_load() {
        refresh().await;
        println!("AstroLink 获取器已加载");
    }
}

impl event::Guest for Component {
    async fn on_event(event_type: event::EventType, event_payload: String) -> String {
        if let event::EventType::PluginMessage = event_type {
            if event_payload.contains("queue.task") {
                with_state(|state| {
                    for key in ["succeeded", "failed", "canceled", "running", "pending"] {
                        if event_payload.contains(&format!("\"status\":\"{key}\"")) {
                            state.message = format!("队列状态：{key}");
                            break;
                        }
                    }
                });
                render_current().await;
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
                format!("{} 项在线资源", state.items.len())
            }
        });
        ui::render_to_text_card(&card_id, &text);
    }
}

export!(Component);
