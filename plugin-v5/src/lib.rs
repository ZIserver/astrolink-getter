//! 环聊同步器 — AstroBox API Level 5 component backend.
//!
//! v5 replaced the element-tree UI with a sandboxed web page. This component keeps
//! the device/source/avatar business logic and exposes small JSON requests plus a
//! `state.changed` push to the page.
//!
//! The important installation change: AstroLink `.canopus` files are submitted to
//! AstroBox's install queue with `resType: canopus`, so no `.face` installer is
//! downloaded or flashed for the module. The Canopus manager itself still uses its
//! activation watchface; that bootstrap requirement is unchanged.

include!(concat!(env!("OUT_DIR"), "/bindings.rs"));

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use astrolink_getter_core::{
    Index, Item, MIRROR_PRESETS, MIRROR_STORAGE_KEY, MirrorEndpoint, MirrorSettings, Model,
    avatar_messages, detect_firmware_model, detect_model, parse_avatar_control, parse_index,
    prepare_avatar_jpeg, preset_by_id, refine_model, sha256_hex,
};
use astrobox::psys_host::storage;
use astrobox::psys_host_v4::mass::{self, DataType, SendOptions};
use astrobox::psys_host_v4::{device, dialog, queue, thirdpartyapp, timer, transport, watchface};
use astrobox::psys_web_v5::register;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use exports::astrobox::psys_web_v5::backend::{EventType, Guest};
use serde_json::{Value, json};
use waki::{Client, Method};

const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const TEST_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const OFFICIAL_MANAGER_URL: &str =
    "https://abox.run/open?source=resv2&id=canopus_manager&provider=OfficialV2";
const MANAGER_ID: &str = "canopus_manager";
const UA: &str = "AstroLink-Companion-v5/0.2.8";
const PROGRESS_EVENT: &str = "astrolink.getter.progress";
const STATE_EVENT: &str = "state.changed";
const RINGCHAT_PACKAGE: &str = "top.zhsdev.ringchat";
const TICK_PAYLOAD: &str = "tick";
const AVATAR_WAIT_READY_TICKS: u32 = 15;
const AVATAR_FALLBACK_TICKS: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum MessageKind {
    #[default]
    Info,
    Success,
    Error,
    Muted,
}

impl MessageKind {
    fn as_str(self) -> &'static str {
        match self {
            MessageKind::Info => "info",
            MessageKind::Success => "success",
            MessageKind::Error => "error",
            MessageKind::Muted => "muted",
        }
    }
}

#[derive(Clone, Default)]
struct State {
    /// Increases for every emitted/returned snapshot so the page can reject a
    /// stale response that arrives after a newer `state.changed` event.
    revision: u64,

    // Data source + device.
    items: Vec<Item>,
    source_name: String,
    source_updated_at: String,
    mirror_settings: MirrorSettings,
    mirror_storage_error: String,
    active_index_mirror: Option<MirrorEndpoint>,
    last_download_mirror: Option<MirrorEndpoint>,
    mirror_testing: bool,
    mirror_testing_id: Option<String>,
    mirror_results: BTreeMap<String, MirrorTestResult>,
    mirror_notice: String,
    mirror_notice_kind: MessageKind,
    device_name: String,
    device_addr: String,
    model: Model,
    firmware: String,
    message: String,
    message_kind: MessageKind,
    loaded: bool,
    refreshing: bool,
    /// A DeviceAction arrived while a refresh was already in flight; run the
    /// device/probe/index flow once more when the current pass finishes.
    refresh_again: bool,
    probing: bool,
    /// Last `watchface.get_watchface_list` result for the connected device.
    watchfaces: Vec<WatchfaceSummary>,
    watchfaces_loaded: bool,
    watchface_error: String,
    /// Canopus modules whose AstroBox queue task completed successfully in
    /// this host session. There is no plugin API to enumerate installed modules.
    confirmed_modules: Vec<String>,

    // Watchface / module installation.
    installing: bool,
    busy_id: Option<String>,
    progress: Option<f32>,
    progress_label: String,
    queue_task_id: Option<String>,

    // Avatar upload.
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

    // One-second timer state.
    timer_ticks: u32,
    interval_id: Option<u64>,
}

#[derive(Clone, Debug)]
struct WatchfaceSummary {
    id: String,
    name: String,
    is_current: bool,
}

#[derive(Clone, Debug)]
struct MirrorTestResult {
    ok: bool,
    latency_ms: u64,
    detail: String,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let state = guard.get_or_insert_with(State::default);
    f(state)
}

fn set_message(state: &mut State, message: impl Into<String>, kind: MessageKind) {
    state.message = message.into();
    state.message_kind = kind;
}

fn clear_message(state: &mut State) {
    state.message.clear();
    state.message_kind = MessageKind::Muted;
}

fn http_get_with_timeout(url: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    let client = Client::new();
    let response = client
        .request(Method::Get, url)
        .header(waki::header::USER_AGENT, UA)
        .connect_timeout(timeout)
        .send()
        .map_err(|error| format!("网络错误：{error}"))?;
    let status = response.status_code();
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    response
        .body()
        .map_err(|error| format!("读取响应失败：{error}"))
}

fn http_get(url: &str) -> Result<Vec<u8>, String> {
    http_get_with_timeout(url, HTTP_CONNECT_TIMEOUT)
}

/// Fetch a file relative to the data source, walking configured mirrors in order.
fn fetch_first(relative: &str) -> Result<(Vec<u8>, MirrorEndpoint), String> {
    let candidates = with_state(|s| s.mirror_settings.ordered_candidates());
    let mut last_error = "没有可用的镜像".to_string();
    for endpoint in candidates {
        match http_get(&format!("{}{relative}", endpoint.url)) {
            Ok(bytes) if !bytes.is_empty() => return Ok((bytes, endpoint)),
            Ok(_) => last_error = format!("{}：下载内容为空", endpoint.label),
            Err(error) => last_error = format!("{}：{error}", endpoint.label),
        }
    }
    Err(last_error)
}

fn set_mirror_notice(state: &mut State, message: impl Into<String>, kind: MessageKind) {
    state.mirror_notice = message.into();
    state.mirror_notice_kind = kind;
}

fn load_mirror_settings() {
    match storage::get(MIRROR_STORAGE_KEY) {
        Ok(Some(raw)) => {
            let parsed = MirrorSettings::from_stored(&raw);
            with_state(|s| {
                s.mirror_settings = parsed;
                s.mirror_storage_error.clear();
            });
        }
        Ok(None) => {
            with_state(|s| {
                s.mirror_settings = MirrorSettings::default();
                s.mirror_storage_error.clear();
            });
        }
        Err(error) => {
            with_state(|s| {
                s.mirror_storage_error = format!("读取镜像配置失败：{error}");
            });
        }
    }
}

fn persist_mirror_settings(settings: &MirrorSettings) -> Option<String> {
    storage::set(MIRROR_STORAGE_KEY, &settings.to_json()).err()
}

fn mirror_label_for(endpoint: &MirrorEndpoint) -> String {
    if let Some(preset) = preset_by_id(&endpoint.id) {
        preset.label.to_string()
    } else if endpoint.id == "custom" {
        "自定义镜像源".to_string()
    } else {
        endpoint.label.clone()
    }
}

fn save_mirror_settings(payload: &str) -> Result<(), String> {
    let value: Value =
        serde_json::from_str(payload).map_err(|error| format!("无效的设置参数：{error}"))?;
    let selected = value
        .get("selected")
        .and_then(Value::as_str)
        .unwrap_or("auto");
    let custom_url = value
        .get("customUrl")
        .and_then(Value::as_str)
        .unwrap_or("");
    let fallback = value
        .get("fallback")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let next = MirrorSettings::from_input(selected, custom_url, fallback)?;
    let storage_err = persist_mirror_settings(&next);
    let (should_refresh_device, should_refresh_index) = with_state(|s| {
        if s.mirror_settings.custom_url != next.custom_url {
            s.mirror_results.remove("custom");
        }
        s.mirror_settings = next;
        if let Some(error) = storage_err.as_deref() {
            s.mirror_storage_error = format!("未能保存配置：{error}");
            set_mirror_notice(
                s,
                format!("已在当前会话生效，但保存失败：{error}"),
                MessageKind::Info,
            );
        } else {
            s.mirror_storage_error.clear();
            set_mirror_notice(s, "已保存镜像源设置，正在更新在线源…", MessageKind::Success);
        }
        let idle = !s.installing && !s.avatar_busy && !s.refreshing && !s.mirror_testing;
        let connected = !s.device_addr.is_empty();
        (idle && connected, idle && !connected)
    });
    push_state();
    if should_refresh_device {
        start_refresh(false);
    } else if should_refresh_index {
        start_index_refresh();
    }
    Ok(())
}

fn reset_mirror_settings() {
    let next = MirrorSettings::default();
    let storage_err = persist_mirror_settings(&next);
    let (should_refresh_device, should_refresh_index) = with_state(|s| {
        s.mirror_settings = next;
        s.mirror_results.clear();
        if let Some(error) = storage_err.as_deref() {
            s.mirror_storage_error = format!("未能保存配置：{error}");
            set_mirror_notice(
                s,
                format!("已恢复默认，但保存失败：{error}"),
                MessageKind::Info,
            );
        } else {
            s.mirror_storage_error.clear();
            set_mirror_notice(s, "已恢复默认镜像源顺序，正在更新在线源…", MessageKind::Success);
        }
        let idle = !s.installing && !s.avatar_busy && !s.refreshing && !s.mirror_testing;
        let connected = !s.device_addr.is_empty();
        (idle && connected, idle && !connected)
    });
    push_state();
    if should_refresh_device {
        start_refresh(false);
    } else if should_refresh_index {
        start_index_refresh();
    }
}

fn start_index_refresh() {
    let start = with_state(|s| {
        if s.refreshing || s.installing || s.avatar_busy {
            return false;
        }
        s.refreshing = true;
        true
    });
    push_state();
    if !start {
        return;
    }
    let _ = wit_bindgen::spawn_local(async move {
        refresh_index().await;
        with_state(|s| {
            s.refreshing = false;
        });
        push_state();
    });
}

fn start_mirror_test(payload: &str) {
    let custom_draft = serde_json::from_str::<Value>(payload)
        .ok()
        .and_then(|value| value.get("customUrl").and_then(Value::as_str).map(String::from));
    let targets = with_state(|s| {
        if s.mirror_testing {
            return None;
        }
        if s.installing || s.avatar_busy {
            set_mirror_notice(s, "当前有安装或上传任务，完成后再测速", MessageKind::Info);
            return None;
        }
        let mut settings = s.mirror_settings.clone();
        if let Some(raw) = custom_draft {
            if !raw.trim().is_empty() {
                match astrolink_getter_core::normalize_mirror_url(&raw) {
                    Ok(url) => settings.custom_url = url,
                    Err(_) => settings.custom_url.clear(),
                }
            } else {
                settings.custom_url.clear();
            }
        }
        s.mirror_testing = true;
        s.mirror_testing_id = None;
        s.mirror_results.clear();
        set_mirror_notice(s, "正在测试镜像源连通性…", MessageKind::Info);
        Some(settings.test_targets())
    });
    push_state();
    let Some(targets) = targets else {
        return;
    };
    let _ = wit_bindgen::spawn_local(async move {
        let total = targets.len();
        let mut ok_count = 0usize;
        for target in targets {
            with_state(|s| {
                s.mirror_testing_id = Some(target.id.clone());
            });
            push_state();
            let started = Instant::now();
            let result = match http_get_with_timeout(
                &format!("{}index.json", target.url),
                TEST_CONNECT_TIMEOUT,
            )
            .and_then(|bytes| parse_index(&bytes))
            {
                Ok(index) if !index.items.is_empty() => {
                    ok_count += 1;
                    MirrorTestResult {
                        ok: true,
                        latency_ms: started.elapsed().as_millis() as u64,
                        detail: format!("可用 · {} 项", index.items.len()),
                    }
                }
                Ok(_) => MirrorTestResult {
                    ok: false,
                    latency_ms: started.elapsed().as_millis() as u64,
                    detail: "index.json 无资源".to_string(),
                },
                Err(error) => MirrorTestResult {
                    ok: false,
                    latency_ms: started.elapsed().as_millis() as u64,
                    detail: error,
                },
            };
            with_state(|s| {
                s.mirror_results.insert(target.id, result);
            });
            push_state();
        }
        with_state(|s| {
            s.mirror_testing = false;
            s.mirror_testing_id = None;
            let kind = if ok_count == 0 {
                MessageKind::Error
            } else {
                MessageKind::Success
            };
            set_mirror_notice(s, format!("测试完成：{ok_count}/{total} 个镜像可用"), kind);
        });
        push_state();
    });
}

fn verify_download(bytes: &[u8], size: u64, sha256: &str, what: &str) -> Result<(), String> {
    if size > 0 && bytes.len() as u64 != size {
        return Err(format!(
            "{what}大小不匹配：{} != {}",
            bytes.len(),
            size
        ));
    }
    if !sha256.is_empty() && sha256_hex(bytes) != sha256 {
        return Err(format!("{what}校验失败，请重试"));
    }
    Ok(())
}

fn validate_manager_download(bytes: &[u8], item: &Item) -> Result<(), String> {
    verify_download(bytes, item.size, &item.sha256, "安装表盘")
}

fn validate_canopus_download(bytes: &[u8], item: &Item) -> Result<(), String> {
    verify_download(bytes, item.size, &item.sha256, "模块包")
}

/// Ask the watch over Xiaomi Vela protobuf: WearPacket{type:SYSTEM,id:2} → DeviceInfo.
/// `DeviceInfo.model` is the real model string; `device.name` may be a user alias.
async fn query_device_identity(addr: &str) -> Option<(String, String)> {
    const REQUEST_JSON: &str = r#"{"type":"SYSTEM","id":2}"#;
    let wire = transport::from_json(
        transport::Protocol::XiaomiVelaV5Protobuf,
        REQUEST_JSON,
    )
    .ok()?;
    let response = transport::request(addr.to_string(), wire).await.ok()?;
    let text = transport::to_json(transport::Protocol::XiaomiVelaV5Protobuf, &response);
    let value: Value = serde_json::from_str(&text).ok()?;
    fn walk(value: &Value, keys: &[&str]) -> Option<String> {
        match value {
            Value::Object(map) => {
                for key in keys {
                    if let Some(text) = map.get(*key).and_then(Value::as_str) {
                        if !text.trim().is_empty() {
                            return Some(text.to_string());
                        }
                    }
                }
                map.values().find_map(|value| walk(value, keys))
            }
            Value::Array(items) => items.iter().find_map(|value| walk(value, keys)),
            _ => None,
        }
    }
    let model = walk(&value, &["model", "productDevice", "product_device"]).unwrap_or_default();
    let firmware =
        walk(&value, &["firmwareVersion", "firmware_version"]).unwrap_or_default();
    Some((model, firmware))
}

fn compat_for(item: &Item, model: Model, firmware: &str) -> &'static str {
    // Older index entries may not carry targets. Keep the v4 model-only fallback
    // for those; a present targets array is always treated as authoritative.
    if item.targets.is_empty() {
        "ok"
    } else if firmware.trim().is_empty() {
        "needFirmware"
    } else if item.target_supported(model, firmware) == Some(true) {
        "ok"
    } else {
        "mismatch"
    }
}

// ---------------------------------------------------------------------------
// State snapshot / push to the web page
// ---------------------------------------------------------------------------

fn snapshot_value(s: &State) -> Value {
    let connected = !s.device_addr.is_empty();
    let model_label = if s.model == Model::Unknown {
        if connected {
            s.device_name.clone()
        } else {
            "未连接设备".to_string()
        }
    } else {
        s.model.label().to_string()
    };
    let mut items = Vec::new();
    let mut compatible_count = 0usize;
    let manager_installed =
        s.watchfaces_loaded && s.watchfaces.iter().any(|face| face.id == MANAGER_ID);
    if connected && s.model != Model::Unknown {
        for item in &s.items {
            if !item.matches(s.model) {
                continue;
            }
            let compat = compat_for(item, s.model, &s.firmware);
            if compat == "ok" {
                compatible_count += 1;
            }
            let installed = if item.is_manager() {
                manager_installed
            } else if item.kind == "canopus" {
                s.confirmed_modules.iter().any(|id| id == &item.id)
            } else {
                false
            };
            items.push(json!({
                "id": item.id,
                "name": item.name,
                "kind": item.kind,
                "description": item.description,
                "version": item.version,
                "size": item.size,
                "hash": item.sha256,
                "targets": item.targets,
                "compat": compat,
                "isManager": item.is_manager(),
                "installed": installed,
                "current": item.is_manager() && s.watchfaces.iter().any(|face| {
                    face.id == MANAGER_ID && face.is_current
                }),
                "busy": s.installing && s.busy_id.as_deref() == Some(item.id.as_str()),
            }));
        }
    }
    let official = connected && !matches!(s.model, Model::Unknown | Model::Band9);
    let avatar_status = if s.avatar_status.is_empty() {
        "选择图片并确认后，手环会自动进入头像同步页面。".to_string()
    } else {
        s.avatar_status.clone()
    };
    json!({
        "revision": s.revision,
        "loaded": s.loaded,
        "connected": connected,
        "refreshing": s.refreshing,
        "device": {
            "name": s.device_name,
            "addr": s.device_addr,
            "modelKey": s.model.key(),
            "modelLabel": model_label,
            "firmware": s.firmware,
        },
        "items": items,
        "compatibleCount": compatible_count,
        "watchfaceLoaded": s.watchfaces_loaded,
        "watchfaceError": s.watchface_error,
        "managerInstalled": manager_installed,
        "watchfaces": s.watchfaces.iter().map(|face| json!({
            "id": face.id,
            "name": face.name,
            "isCurrent": face.is_current,
        })).collect::<Vec<_>>(),
        "confirmedModules": s.confirmed_modules,
        "official": official,
        "officialManagerUrl": OFFICIAL_MANAGER_URL,
        "message": s.message,
        "messageKind": s.message_kind.as_str(),
        "install": {
            "active": s.installing,
            "itemId": s.busy_id,
            "progress": s.progress,
            "progressLabel": s.progress_label,
            "queueTaskId": s.queue_task_id,
        },
        "avatar": {
            "busy": s.avatar_busy,
            "progress": s.avatar_progress,
            "status": avatar_status,
            "error": s.avatar_error,
            "preview": s.avatar_preview,
            "hasPending": s.avatar_pending.is_some(),
            "waitingReady": s.avatar_waiting_ready,
        },
        "source": {
            "name": s.source_name,
            "updatedAt": s.source_updated_at,
            "itemCount": s.items.len(),
        },
        "mirror": {
            "selected": s.mirror_settings.selected,
            "customUrl": s.mirror_settings.custom_url,
            "fallback": s.mirror_settings.fallback,
            "activeIndexId": s.active_index_mirror.as_ref().map(|m| m.id.as_str()),
            "activeIndexLabel": s.active_index_mirror.as_ref().map(mirror_label_for),
            "activeIndexUrl": s.active_index_mirror.as_ref().map(|m| m.url.as_str()),
            "lastDownloadId": s.last_download_mirror.as_ref().map(|m| m.id.as_str()),
            "lastDownloadLabel": s.last_download_mirror.as_ref().map(mirror_label_for),
            "lastDownloadUrl": s.last_download_mirror.as_ref().map(|m| m.url.as_str()),
            "testing": s.mirror_testing,
            "testingId": s.mirror_testing_id,
            "storageOk": s.mirror_storage_error.is_empty(),
            "storageError": s.mirror_storage_error,
            "notice": s.mirror_notice,
            "noticeKind": s.mirror_notice_kind.as_str(),
            "options": MIRROR_PRESETS.iter().map(|preset| json!({
                "id": preset.id,
                "label": preset.label,
                "note": preset.note,
                "url": preset.url,
            })).collect::<Vec<_>>(),
            "results": s.mirror_results.iter().map(|(id, result)| {
                (id.clone(), json!({
                    "ok": result.ok,
                    "latencyMs": result.latency_ms,
                    "detail": result.detail,
                }))
            }).collect::<serde_json::Map<String, Value>>(),
        },
    })
}

fn snapshot_json() -> String {
    with_state(|state| {
        state.revision = state.revision.wrapping_add(1);
        snapshot_value(state).to_string()
    })
}

/// Push a complete state snapshot. The page calls `state.get` on load so an event
/// emitted before the page was ready is never required for correctness.
fn push_state() {
    let payload = snapshot_json();
    let _ = astrobox::psys_web_v5::host::emit(STATE_EVENT, &payload);
}

// ---------------------------------------------------------------------------
// Device list / online index
// ---------------------------------------------------------------------------

/// Start a background refresh; the web request returns immediately because the
/// host cancels `on-web-request` after 15 seconds.
fn start_refresh(manual: bool) {
    let spawn = with_state(|s| {
        if manual && (s.installing || s.avatar_busy) {
            set_message(s, "当前任务进行中，完成后再刷新列表", MessageKind::Info);
            return false;
        }
        if s.refreshing {
            return false;
        }
        s.refreshing = true;
        if manual {
            set_message(s, "正在刷新设备与在线源…", MessageKind::Info);
        }
        true
    });
    push_state();
    if !spawn {
        return;
    }
    let _ = wit_bindgen::spawn_local(async move {
        let mut manual_now = manual;
        loop {
            refresh_flow(manual_now).await;
            let again = with_state(|s| {
                s.refreshing = false;
                if s.message == "正在刷新设备与在线源…" {
                    clear_message(s);
                }
                let again = std::mem::take(&mut s.refresh_again);
                if again {
                    s.refreshing = true;
                }
                again
            });
            push_state();
            if !again {
                break;
            }
            manual_now = false;
        }
    });
}

/// One refresh pass: device list → DeviceInfo probe + index fetch.
///
/// The probe is started before the HTTP index request and only the probe is
/// awaited by the task that owns it. A slow/blocked online source can therefore
/// never delay reading the firmware version. `manual` forces a fresh DeviceInfo
/// request even when the firmware is already known.
async fn refresh_flow(manual: bool) {
    if !refresh_device().await {
        return;
    }
    let addr = with_state(|s| s.device_addr.clone());
    if !addr.is_empty() {
        refresh_watchfaces(addr).await;
    }
    start_probe(manual);
    refresh_index().await;
}

/// Query the actual watchface inventory. v5 exposes this host API; there is no
/// corresponding API for installed Canopus modules (queue only reports tasks
/// submitted by this plugin).
async fn refresh_watchfaces(addr: String) {
    match watchface::get_watchface_list(addr.clone()).await {
        Ok(list) => {
            let faces: Vec<WatchfaceSummary> = list
                .iter()
                .map(|face| WatchfaceSummary {
                    id: face.id.clone(),
                    name: face.name.clone(),
                    is_current: face.is_current,
                })
                .collect();
            let changed = with_state(|s| {
                if s.device_addr != addr {
                    return false;
                }
                s.watchfaces = faces;
                s.watchfaces_loaded = true;
                s.watchface_error.clear();
                true
            });
            if changed {
                push_state();
            }
        }
        Err(error) => {
            let changed = with_state(|s| {
                if s.device_addr != addr || s.watchface_error == error {
                    return false;
                }
                s.watchface_error = error;
                true
            });
            if changed {
                push_state();
            }
        }
    }
}

async fn refresh_device() -> bool {
    let devices = device::get_connected_device_list().await;
    let (device_name, device_addr) = match devices.first() {
        Some(first) => (first.name.clone(), first.addr.clone()),
        None => ("未连接设备".to_string(), String::new()),
    };
    let connected = !device_addr.is_empty();
    let detected = detect_model(&device_name);

    with_state(|s| {
        let same_device = s.device_addr == device_addr;
        s.device_name = device_name.clone();
        s.device_addr = device_addr.clone();
        if !same_device || !connected {
            s.firmware.clear();
            s.model = detected;
            s.probing = false;
            s.watchfaces.clear();
            s.watchfaces_loaded = false;
            s.watchface_error.clear();
            s.confirmed_modules.clear();
        } else if s.model == Model::Unknown {
            s.model = detected;
        }
        if !connected {
            s.items.clear();
            if s.queue_task_id.is_none() {
                s.installing = false;
                s.busy_id = None;
                s.progress = None;
                s.progress_label.clear();
            }
            set_message(
                s,
                "在 AstroBox 连接手环后，这里会自动刷新。",
                MessageKind::Muted,
            );
        } else if s.message == "在 AstroBox 连接手环后，这里会自动刷新。" {
            clear_message(s);
        }
        s.loaded = true;
    });
    push_state();
    connected
}

async fn refresh_index() {
    let candidates = with_state(|s| s.mirror_settings.ordered_candidates());
    let mut fetched: Option<(Index, MirrorEndpoint)> = None;
    let mut error = String::new();
    for endpoint in candidates {
        match http_get(&format!("{}index.json", endpoint.url))
            .and_then(|bytes| parse_index(&bytes))
        {
            Ok(index) if !index.items.is_empty() => {
                fetched = Some((index, endpoint));
                break;
            }
            Ok(_) => error = format!("{}：index.json 没有资源", endpoint.label),
            Err(value) => error = format!("{}：{value}", endpoint.label),
        }
    }

    with_state(|s| {
        if let Some((
            Index {
                name,
                updated_at,
                items,
            },
            endpoint,
        )) = fetched
        {
            s.items = items;
            s.source_name = name;
            s.source_updated_at = updated_at;
            s.active_index_mirror = Some(endpoint);
            if s.message.starts_with("拉取在线源失败")
                || s.message.starts_with("index.json")
                || s.message == "正在刷新设备与在线源…"
            {
                clear_message(s);
            }
            if s.mirror_notice.ends_with("正在更新在线源…") {
                set_mirror_notice(s, "已切换并刷新在线源", MessageKind::Success);
            }
        } else {
            if s.items.is_empty() {
                set_message(s, format!("拉取在线源失败：{error}"), MessageKind::Error);
            }
            if s.mirror_notice.ends_with("正在更新在线源…") {
                set_mirror_notice(
                    s,
                    format!("配置已生效，但在线源拉取失败：{error}"),
                    MessageKind::Error,
                );
            }
        }
        s.loaded = true;
    });
    push_state();
}

/// Start a DeviceInfo probe unless one is already in flight. Normal refreshes
/// only probe while the firmware is unknown; a manual refresh forces one even
/// when the previous firmware value is still present.
fn start_probe(force: bool) {
    let start = with_state(|s| {
        if s.device_addr.is_empty()
            || s.probing
            || (!force && !s.firmware.is_empty() && s.model != Model::Unknown)
        {
            return false;
        }
        s.probing = true;
        true
    });
    if !start {
        return;
    }
    // Capture the address now: if the device changes before this task gets to
    // run, the stale probe must not read/query the new device.
    let addr = with_state(|s| s.device_addr.clone());
    let _ = wit_bindgen::spawn_local(async move {
        probe_device_identity(addr).await;
    });
}

async fn probe_device_identity(addr: String) {
    let answer = query_device_identity(&addr).await;
    let changed = with_state(|s| {
        if s.device_addr != addr {
            // The device changed (or disconnected) while the probe was in
            // flight. Leave `probing` alone: a newer probe may own it now.
            return false;
        }
        s.probing = false;
        let Some((raw_model, raw_firmware)) = answer else {
            return false;
        };
        let mut changed = false;
        let mut detected = refine_model(s.model, &raw_model);
        if detected == Model::Unknown {
            // REDMI Watch 6 returns the hardware SKU (`M2523W1`) as its
            // DeviceInfo model; the firmware version is an additional
            // unambiguous identity for the versions with a known mapping.
            detected = detect_firmware_model(&raw_firmware);
        }
        if detected != Model::Unknown && detected != s.model {
            s.model = detected;
            changed = true;
        }
        if !raw_firmware.is_empty() && s.firmware != raw_firmware {
            s.firmware = raw_firmware.clone();
            changed = true;
        }
        changed
    });
    if changed {
        push_state();
    }
}

// ---------------------------------------------------------------------------
// Installation
// ---------------------------------------------------------------------------

fn install_failed(message: impl Into<String>) {
    with_state(|s| {
        s.installing = false;
        s.busy_id = None;
        s.queue_task_id = None;
        s.progress = None;
        s.progress_label.clear();
        set_message(s, message, MessageKind::Error);
    });
    push_state();
}

fn start_install(id: String) {
    let start = with_state(|s| {
        if s.installing {
            set_message(s, "已有安装任务正在进行，请稍候", MessageKind::Info);
            return false;
        }
        if s.avatar_busy {
            set_message(s, "请等待头像上传完成后再安装", MessageKind::Info);
            return false;
        }
        if !s.items.iter().any(|item| item.id == id) {
            set_message(s, "找不到这个资源，请刷新后重试", MessageKind::Error);
            return false;
        }
        s.installing = true;
        s.busy_id = Some(id.clone());
        s.progress = None;
        s.progress_label.clear();
        s.queue_task_id = None;
        clear_message(s);
        true
    });
    push_state();
    if start {
        let _ = wit_bindgen::spawn_local(async move {
            install_task(id).await;
            with_state(|s| {
                // A canopus queue task keeps `installing` true until its queue.task
                // terminal event arrives. Everything else ends in this task.
                if s.queue_task_id.is_none() {
                    s.installing = false;
                    s.busy_id = None;
                }
            });
            push_state();
        });
    }
}

async fn install_task(id: String) {
    install_inner(id).await;
}

async fn install_inner(id: String) {
    let snapshot = with_state(|s| {
        let item = s.items.iter().find(|item| item.id == id).cloned();
        (
            item,
            s.device_addr.clone(),
            s.model,
            s.firmware.clone(),
        )
    });
    let (Some(item), addr, model, firmware) = snapshot else {
        install_failed("找不到这个资源，请刷新后重试");
        return;
    };
    if addr.is_empty() {
        install_failed("请先在 AstroBox 连接手环");
        return;
    }
    if item.is_manager() && model != Model::Band9 {
        install_failed("Canopus 魔改安装表盘仅对小米手环 9 / NFC 开放");
        return;
    }

    if item.kind == "canopus" {
        match watchface::get_watchface_list(addr.clone()).await {
            Ok(list) if list.iter().any(|face| face.id == MANAGER_ID) => {}
            Ok(_) if model == Model::Band9 => {
                with_state(|s| {
                    set_message(s, "未安装 Canopus 管理器，正在自动获取…", MessageKind::Info)
                });
                push_state();
                let manager = with_state(|s| {
                    s.items
                        .iter()
                        .find(|candidate| candidate.is_manager())
                        .cloned()
                });
                if let Some(manager) = manager {
                    perform_install(manager, addr, model, firmware).await;
                } else {
                    install_failed("在线源缺少 Canopus 管理器");
                }
                return;
            }
            Ok(_) => {
                dialog::open_url(OFFICIAL_MANAGER_URL);
                with_state(|s| {
                    set_message(s, "未安装 Canopus 管理器，已打开官方安装页", MessageKind::Info)
                });
                push_state();
                return;
            }
            Err(error) => {
                install_failed(format!("读取表盘列表失败：{error}"));
                return;
            }
        }
    }

    perform_install(item, addr, model, firmware).await;
}

async fn perform_install(item: Item, addr: String, mut model: Model, mut firmware: String) {
    // Both .canopus files and the manager face carry exact targets. Make sure we
    // can name the connected firmware before downloading; a mismatch is rejected
    // here instead of being discovered after the whole file is transferred.
    if firmware.trim().is_empty() {
        if let Some((raw_model, raw_firmware)) = query_device_identity(&addr).await {
            let detected = refine_model(model, &raw_model);
            if detected != Model::Unknown {
                model = detected;
            }
            firmware = raw_firmware.clone();
            with_state(|s| {
                if s.device_addr == addr {
                    s.model = model;
                    if !raw_firmware.is_empty() {
                        s.firmware = raw_firmware;
                    }
                }
            });
            push_state();
        }
    }
    if let Some(false) = item.target_supported(model, &firmware) {
        let noun = if item.kind == "watchface" {
            "安装表盘"
        } else {
            "模块"
        };
        install_failed(format!("该{noun}未适配当前固件 {firmware}"));
        return;
    }
    if firmware.trim().is_empty() && !item.targets.is_empty() {
        install_failed("正在读取手环固件版本，请稍后重试");
        return;
    }

    if item.kind == "canopus" {
        if item.file.trim().is_empty() {
            install_failed("在线源里的模块文件为空");
            return;
        }
        with_state(|s| {
            s.progress = None;
            s.progress_label.clear();
            set_message(s, format!("正在下载 {} 的 .canopus…", item.name), MessageKind::Info);
        });
        push_state();

        let (bytes, endpoint) = match fetch_first(&item.file) {
            Ok(result) => result,
            Err(error) => {
                install_failed(format!("下载失败：{error}"));
                return;
            }
        };
        with_state(|s| {
            s.last_download_mirror = Some(endpoint);
        });
        if let Err(error) = validate_canopus_download(&bytes, &item) {
            install_failed(error);
            return;
        }

        with_state(|s| {
            s.progress = Some(0.04);
            s.progress_label = "正在送入 AstroBox 安装队列…".to_string();
            clear_message(s);
        });
        push_state();

        let task = queue::PackageInstallTask {
            name: format!("{} v{}", item.name, item.version),
            description: Some(format!(
                "直接安装 .canopus 模块 · 固件 {}",
                if firmware.trim().is_empty() {
                    "未知"
                } else {
                    firmware.as_str()
                }
            )),
            icon: None,
            device_addr: addr,
            res_type: queue::PackageType::Canopus,
            source: queue::InstallSource::Bytes(bytes),
            watchface_id: None,
        };
        match queue::enqueue_package(task).await {
            Ok(task_id) => {
                with_state(|s| {
                    s.queue_task_id = Some(task_id);
                    s.progress = Some(0.0);
                    s.progress_label = "已加入 AstroBox 安装队列，等待开始…".to_string();
                });
                push_state();
            }
            Err(error) => install_failed(format!("加入安装队列失败：{error}")),
        }
        return;
    }

    if item.kind == "watchface" {
        // The Canopus manager bootstrap is still a watchface. Keep the v4 path:
        // mass.send writes it under the custom `canopus_manager` id and switches to
        // it so the user can press Run. Only this managed item uses a face now.
        if !item.is_manager() {
            install_failed("未知的安装表盘类型");
            return;
        }
        let face_id = MANAGER_ID.to_string();
        with_state(|s| {
            s.progress = None;
            s.progress_label.clear();
            set_message(
                s,
                format!("正在下载 {} 的安装表盘…", item.name),
                MessageKind::Info,
            );
        });
        push_state();

        let (bytes, endpoint) = match fetch_first(&item.file) {
            Ok(result) => result,
            Err(error) => {
                install_failed(format!("下载失败：{error}"));
                return;
            }
        };
        with_state(|s| {
            s.last_download_mirror = Some(endpoint);
        });
        if let Err(error) = validate_manager_download(&bytes, &item) {
            install_failed(error);
            return;
        }

        with_state(|s| {
            s.progress = Some(0.0);
            s.progress_label = "正在写入 Canopus 安装表盘".to_string();
            clear_message(s);
        });
        push_state();

        let options = SendOptions {
            watchface_id: Some(face_id.clone()),
            package_name: None,
            progress_event: Some(PROGRESS_EVENT.to_string()),
        };
        match mass::send(addr.clone(), DataType::Watchface, bytes, options).await {
            Ok(()) => {
                with_state(|s| {
                    s.progress = Some(1.0);
                    s.progress_label = "安装完成".to_string();
                });
                push_state();
                after_manager_install(addr, face_id).await;
            }
            Err(error) => install_failed(format!("安装失败：{error}")),
        }
        return;
    }

    install_failed("不支持的资源类型");
}

/// MASS send returns after the device acknowledged the watchface. Switch to it so
/// the user can press Run; v5 has no delete-watchface API, so the manager remains
/// the activation watchface (and must not be deleted on Band 9).
async fn after_manager_install(addr: String, face_id: String) {
    let final_message;
    match watchface::get_watchface_list(addr.clone()).await {
        Ok(list) if list.iter().any(|face| face.id == face_id) => {
            match watchface::set_current_watchface(addr.clone(), face_id.clone()).await {
                Ok(_) => {
                    final_message =
                        "已切换到 Canopus 安装表盘，请在表盘运行「Run」。".to_string();
                }
                Err(error) => {
                    final_message =
                        format!("安装成功，但切换表盘失败：{error}。请手动切换到安装表盘运行。");
                }
            }
        }
        Ok(_) => {
            final_message =
                "安装成功，但表盘列表暂未出现安装表盘，请稍后刷新。".to_string();
        }
        Err(error) => {
            final_message = format!("安装成功，但读取表盘列表失败：{error}。");
        }
    }
    let severity = if final_message.contains("失败") || final_message.contains("暂未出现") {
        MessageKind::Info
    } else {
        MessageKind::Success
    };
    with_state(|s| {
        s.installing = false;
        s.busy_id = None;
        s.progress = Some(1.0);
        s.progress_label = "安装完成".to_string();
        set_message(s, final_message, severity);
    });
    push_state();
    refresh_watchfaces(addr).await;
}

// ---------------------------------------------------------------------------
// Host events: MASS progress + canopus queue task progress
// ---------------------------------------------------------------------------

fn host_message_inner(payload: &str, wanted_name: &str) -> Option<Value> {
    if payload.len() > 16 * 1024 {
        return None;
    }
    let outer: Value = serde_json::from_str(payload).ok()?;
    if outer.get("host").and_then(Value::as_bool) != Some(true)
        || outer.get("eventName").and_then(Value::as_str) != Some(wanted_name)
    {
        return None;
    }
    let inner = outer.get("payload")?.as_str()?;
    serde_json::from_str(inner).ok()
}

fn parse_progress_event(payload: &str) -> Option<f32> {
    let inner = host_message_inner(payload, PROGRESS_EVENT)?;
    inner
        .get("progress")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .map(|value| (value as f32).clamp(0.0, 1.0))
}

struct QueueUpdate {
    task_id: String,
    status: String,
    progress: Option<f32>,
    error_code: Option<String>,
    error_detail: Option<String>,
}

fn parse_queue_update(payload: &str) -> Option<QueueUpdate> {
    let inner = host_message_inner(payload, "queue.task")?;
    let as_text = |key: &str| -> Option<String> {
        match inner.get(key)? {
            Value::String(text) if !text.is_empty() => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        }
    };
    Some(QueueUpdate {
        task_id: inner.get("taskId")?.as_str()?.to_string(),
        status: inner.get("status")?.as_str()?.to_string(),
        progress: inner
            .get("progress")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .map(|value| (value as f32).clamp(0.0, 1.0)),
        error_code: as_text("errorCode"),
        error_detail: as_text("errorDetail"),
    })
}

fn handle_queue_update(update: QueueUpdate) {
    let mut changed = false;
    with_state(|s| {
        if s.queue_task_id.as_deref() != Some(update.task_id.as_str()) {
            return;
        }
        changed = true;
        if let Some(progress) = update.progress {
            s.progress = Some(progress);
        }
        match update.status.as_str() {
            "pending" => {
                s.progress_label = "已加入 AstroBox 安装队列，等待开始…".to_string();
            }
            "running" => {
                s.progress_label = "AstroBox 正在安装模块…".to_string();
            }
            "waiting_device" => {
                s.progress_label = "等待手环重新连接…".to_string();
            }
            "succeeded" => {
                s.progress = Some(1.0);
                s.progress_label = "安装完成".to_string();
                s.installing = false;
                if let Some(id) = s.busy_id.take() {
                    if !s.confirmed_modules.iter().any(|known| known == &id) {
                        s.confirmed_modules.push(id);
                    }
                }
                s.busy_id = None;
                s.queue_task_id = None;
                set_message(
                    s,
                    "AstroLink 已直接安装（未使用模块安装表盘）。请打开 Canopus 管理器 → 模块 → 启用，重启手环后再切回管理器激活表盘点 Run。",
                    MessageKind::Success,
                );
            }
            "failed" => {
                let detail = update
                    .error_detail
                    .filter(|text| !text.trim().is_empty())
                    .or(update.error_code)
                    .unwrap_or_else(|| "未知错误".to_string());
                s.installing = false;
                s.busy_id = None;
                s.queue_task_id = None;
                s.progress = None;
                s.progress_label.clear();
                set_message(s, format!("安装失败：{detail}"), MessageKind::Error);
            }
            "canceled" => {
                s.installing = false;
                s.busy_id = None;
                s.queue_task_id = None;
                s.progress = None;
                s.progress_label.clear();
                set_message(s, "已取消安装", MessageKind::Info);
            }
            _ => {}
        }
    });
    if changed {
        push_state();
    }
}

fn handle_plugin_message(payload: &str) {
    if let Some(progress) = parse_progress_event(payload) {
        let active = with_state(|s| {
            if s.installing && s.queue_task_id.is_none() && s.progress.is_some() {
                s.progress = Some(progress);
                true
            } else {
                false
            }
        });
        if active {
            push_state();
        }
    }
    if let Some(update) = parse_queue_update(payload) {
        handle_queue_update(update);
    }
}

// ---------------------------------------------------------------------------
// Avatar upload over RingChat interconnect
// ---------------------------------------------------------------------------

fn reset_avatar_outbox(state: &mut State) {
    state.avatar_queue.clear();
    state.avatar_queue_index = 0;
    state.avatar_transfer_id.clear();
    state.avatar_waiting_ack = false;
    state.avatar_retry_count = 0;
}

fn avatar_failed(message: impl Into<String>, error: bool) {
    with_state(|s| {
        s.avatar_busy = false;
        s.avatar_waiting_ready = false;
        s.avatar_progress = None;
        reset_avatar_outbox(s);
        s.avatar_status = message.into();
        s.avatar_error = error;
    });
    push_state();
}

fn start_avatar_choose() {
    let proceed = with_state(|s| {
        if s.avatar_busy || s.installing {
            s.avatar_status = "请等待当前安装或上传完成".to_string();
            s.avatar_error = false;
            return false;
        }
        if s.device_addr.is_empty() {
            s.avatar_status = "请先在 AstroBox 连接手环".to_string();
            s.avatar_error = true;
            return false;
        }
        s.avatar_busy = true;
        s.avatar_progress = None;
        s.avatar_status = "请选择 PNG / JPEG 图片".to_string();
        s.avatar_error = false;
        true
    });
    push_state();
    if proceed {
        let _ = wit_bindgen::spawn_local(async {
            choose_avatar().await;
        });
    }
}

async fn choose_avatar() {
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
            avatar_failed(
                if canceled {
                    "已取消选择头像".to_string()
                } else {
                    format!("选择图片失败：{error}")
                },
                !canceled,
            );
            return;
        }
    };
    if picked.data.is_empty() {
        avatar_failed("未选择头像", false);
        return;
    }
    let jpeg = match prepare_avatar_jpeg(&picked.data) {
        Ok(jpeg) => jpeg,
        Err(error) => {
            avatar_failed(error, true);
            return;
        }
    };
    if let Err(error) = avatar_messages(&jpeg) {
        avatar_failed(error, false);
        return;
    }
    let preview = format!("data:image/jpeg;base64,{}", BASE64.encode(&jpeg));
    let kb = ((jpeg.len() as f32 / 1024.0).max(0.1)).round() as u32;
    with_state(|s| {
        s.avatar_busy = false;
        s.avatar_pending = Some(jpeg);
        s.avatar_preview = Some(preview);
        s.avatar_progress = None;
        s.avatar_status = format!("已选择图片 · {kb} KB · 点击「确认上传」后发送");
        s.avatar_error = false;
        s.avatar_waiting_ready = false;
    });
    push_state();
}

fn cancel_pending_avatar() {
    let changed = with_state(|s| {
        if s.avatar_busy {
            return false;
        }
        s.avatar_pending = None;
        s.avatar_preview = None;
        s.avatar_progress = None;
        s.avatar_status = "已取消上传".to_string();
        s.avatar_error = false;
        s.avatar_waiting_ready = false;
        true
    });
    if changed {
        push_state();
    }
}

fn start_avatar_confirm() {
    let proceed = with_state(|s| {
        if s.installing || s.avatar_busy {
            s.avatar_status = "请等待当前安装或上传完成".to_string();
            s.avatar_error = false;
            return false;
        }
        if s.avatar_pending.is_none() {
            s.avatar_status = "请先选择头像".to_string();
            s.avatar_error = false;
            return false;
        }
        if s.device_addr.is_empty() {
            s.avatar_status = "连接已断开，请重新连接手环".to_string();
            s.avatar_error = true;
            return false;
        }
        s.avatar_busy = true;
        s.avatar_waiting_ready = false;
        s.avatar_progress = Some(0.01);
        s.avatar_status = "正在打开手环「头像同步」页面…".to_string();
        s.avatar_error = false;
        true
    });
    push_state();
    if proceed {
        let _ = wit_bindgen::spawn_local(async {
            confirm_avatar_upload().await;
        });
    }
}

async fn confirm_avatar_upload() {
    let addr = with_state(|s| s.device_addr.clone());
    if addr.is_empty() {
        avatar_failed("连接已断开，请重新连接手环", true);
        return;
    }
    if let Err(error) =
        register::register_interconnect_recv(addr.clone(), RINGCHAT_PACKAGE.to_string()).await
    {
        avatar_failed(format!("注册手环通信失败：{error}"), true);
        return;
    }
    let apps = match thirdpartyapp::get_thirdparty_app_list(addr.clone()).await {
        Ok(apps) => apps,
        Err(error) => {
            avatar_failed(format!("读取手环应用列表失败：{error}"), true);
            return;
        }
    };
    let Some(app) = apps
        .into_iter()
        .find(|app| app.package_name == RINGCHAT_PACKAGE)
    else {
        avatar_failed(
            "手环未安装「环聊」快应用，请先安装 0.1.29 或更新版本",
            true,
        );
        return;
    };
    with_state(|s| {
        s.avatar_waiting_ready = true;
        s.avatar_wait_started = s.timer_ticks;
        s.avatar_progress = Some(0.02);
        s.avatar_status = "已打开手环同步页面，等待手环确认…".to_string();
        s.avatar_error = false;
    });
    push_state();
    if let Err(error) = thirdpartyapp::launch_qa(addr, app, "pages/avatar-sync".to_string()).await {
        avatar_failed(format!("打开手环同步页面失败：{error}"), true);
        return;
    }
    push_state();
}

async fn pump_avatar_outbox() {
    let Some((addr, message, index, total)) = with_state(|s| {
        if !s.avatar_busy || s.avatar_waiting_ack {
            return None;
        }
        let message = s.avatar_queue.get(s.avatar_queue_index)?.clone();
        Some((
            s.device_addr.clone(),
            message,
            s.avatar_queue_index,
            s.avatar_queue.len(),
        ))
    }) else {
        return;
    };
    if addr.is_empty() {
        avatar_failed("连接已断开，请重新连接手环", true);
        return;
    }
    match astrobox::psys_host_v4::interconnect::send_qaic_message(
        addr,
        RINGCHAT_PACKAGE.to_string(),
        message,
    )
    .await
    {
        Ok(()) => {
            let mut changed = false;
            with_state(|s| {
                if s.avatar_busy {
                    s.avatar_waiting_ack = true;
                    s.avatar_last_sent_tick = s.timer_ticks;
                    s.avatar_progress =
                        Some(0.05 + 0.93 * (index as f32 / total.max(1) as f32));
                    s.avatar_status = if index == 0 {
                        "正在发送头像信息…".to_string()
                    } else if index + 1 >= total {
                        "正在确认头像同步…".to_string()
                    } else {
                        format!("正在发送头像… {}/{}", index, total.saturating_sub(2))
                    };
                    changed = true;
                }
            });
            if changed {
                push_state();
            }
        }
        Err(error) => {
            avatar_failed(
                format!("发送失败：{error}。请确认手环亮屏并打开同步页面后重试。"),
                true,
            );
        }
    }
}

async fn send_pending_avatar() {
    let (addr, jpeg) = with_state(|s| (s.device_addr.clone(), s.avatar_pending.clone()));
    if addr.is_empty() {
        avatar_failed("连接已断开，请重新连接手环", true);
        return;
    }
    let Some(jpeg) = jpeg else {
        avatar_failed("没有待上传的头像，请重新选择图片", true);
        return;
    };
    let messages = match avatar_messages(&jpeg) {
        Ok(messages) => messages,
        Err(error) => {
            avatar_failed(error, true);
            return;
        }
    };
    let total = messages.len();
    let transfer_id: String = sha256_hex(&jpeg).chars().take(16).collect();
    with_state(|s| {
        s.avatar_busy = true;
        s.avatar_waiting_ready = false;
        s.avatar_progress = Some(0.03);
        s.avatar_status = format!("正在同步头像，共 {} 段…", total.saturating_sub(2));
        s.avatar_error = false;
        s.avatar_queue = messages;
        s.avatar_queue_index = 0;
        s.avatar_transfer_id = transfer_id;
        s.avatar_waiting_ack = false;
        s.avatar_last_sent_tick = s.timer_ticks;
        s.avatar_retry_count = 0;
    });
    push_state();
    pump_avatar_outbox().await;
}

fn handle_interconnect_message(payload: &str) {
    match parse_avatar_control(payload) {
        Some((kind, _, _)) if kind == "ready" => {
            let start = with_state(|s| {
                if s.avatar_busy && s.avatar_waiting_ready && s.avatar_pending.is_some() {
                    s.avatar_waiting_ready = false;
                    true
                } else {
                    false
                }
            });
            if start {
                with_state(|s| {
                    if s.avatar_busy {
                        s.avatar_status = "手环同步页面已就绪，正在发送头像…".to_string();
                        s.avatar_error = false;
                    }
                });
                push_state();
                let _ = wit_bindgen::spawn_local(async {
                    send_pending_avatar().await;
                });
            }
        }
        Some((kind, n, id)) if kind == "ack" => {
            let outcome = with_state(|s| {
                if !s.avatar_busy || !s.avatar_waiting_ack {
                    return 0;
                }
                if n < 0 || n as usize != s.avatar_queue_index {
                    return 0;
                }
                if id != s.avatar_transfer_id {
                    return 0;
                }
                s.avatar_waiting_ack = false;
                s.avatar_retry_count = 0;
                s.avatar_queue_index += 1;
                if s.avatar_queue_index >= s.avatar_queue.len() {
                    s.avatar_busy = false;
                    s.avatar_waiting_ready = false;
                    s.avatar_progress = None;
                    s.avatar_pending = None;
                    s.avatar_status = "头像已发送，请在手环同步页面查看结果。".to_string();
                    s.avatar_error = false;
                    reset_avatar_outbox(s);
                    2
                } else {
                    1
                }
            });
            if outcome == 2 {
                push_state();
            } else if outcome == 1 {
                let _ = wit_bindgen::spawn_local(async {
                    pump_avatar_outbox().await;
                });
            }
        }
        Some((kind, _, _)) if kind == "cancel" => {
            let changed = with_state(|s| {
                if s.avatar_busy && s.avatar_waiting_ready {
                    s.avatar_waiting_ready = false;
                    s.avatar_busy = false;
                    s.avatar_progress = None;
                    reset_avatar_outbox(s);
                    s.avatar_status = "已取消同步，可重新确认上传。".to_string();
                    s.avatar_error = false;
                    true
                } else {
                    false
                }
            });
            if changed {
                push_state();
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// One-second timer
// ---------------------------------------------------------------------------

fn timer_payload_is_tick(payload: &str) -> bool {
    serde_json::from_str::<Value>(payload)
        .ok()
        .is_some_and(|value| {
            value.get("kind").and_then(Value::as_str) == Some("interval")
                && value.get("payload").and_then(Value::as_str) == Some(TICK_PAYLOAD)
        })
}

fn handle_tick() {
    let (waiting, need_probe, avatar_timed_out, avatar_fallback_send, avatar_resend, avatar_finished) =
        with_state(|s| {
            s.timer_ticks = s.timer_ticks.wrapping_add(1);
            let need_probe = !s.device_addr.is_empty()
                && (s.firmware.is_empty() || s.model == Model::Unknown)
                && !s.probing
                && s.timer_ticks % 3 == 0;
            // An unknown display/model name combined with a known firmware
            // must not re-enter refresh every second forever (the previous
            // condition spun on the loading page for REDMI Watch 6 `.031`).
            let waiting = s.device_addr.is_empty()
                || (s.model == Model::Unknown && s.firmware.is_empty());
            let avatar_timed_out = s.avatar_busy
                && s.avatar_waiting_ready
                && s.timer_ticks.wrapping_sub(s.avatar_wait_started)
                    >= AVATAR_WAIT_READY_TICKS;
            let mut avatar_fallback_send = false;
            let mut avatar_finished = false;
            if avatar_timed_out {
                s.avatar_waiting_ready = false;
                s.avatar_busy = false;
                s.avatar_progress = None;
                reset_avatar_outbox(s);
                s.avatar_status = "等待手环同步页面响应超时，请确认手环亮屏并打开环聊后重试。"
                    .to_string();
                s.avatar_error = true;
            } else if s.avatar_busy
                && s.avatar_waiting_ready
                && s.timer_ticks.wrapping_sub(s.avatar_wait_started) >= AVATAR_FALLBACK_TICKS
            {
                // launch-qa returning Ok only means the packet was queued. If the
                // app did not report ready, still send the header: its receiver routes
                // to the sync page for a vh/header message.
                s.avatar_waiting_ready = false;
                s.avatar_status = "同步页面暂未响应，正在直接发送头像…".to_string();
                avatar_fallback_send = true;
            }
            let mut avatar_resend = false;
            if s.avatar_busy
                && s.avatar_waiting_ack
                && s.timer_ticks.wrapping_sub(s.avatar_last_sent_tick) >= 1
            {
                if s.avatar_retry_count >= 1 {
                    // Some phone AB builds accept quick-app -> plugin messages
                    // without forwarding them. After one resend advance instead of
                    // blocking forever; RingChat's receiver is idempotent.
                    s.avatar_waiting_ack = false;
                    s.avatar_retry_count = 0;
                    let next = s.avatar_queue_index + 1;
                    if next >= s.avatar_queue.len() {
                        s.avatar_busy = false;
                        s.avatar_progress = None;
                        s.avatar_pending = None;
                        s.avatar_status = "头像已发送，请在手环同步页面查看结果。".to_string();
                        s.avatar_error = false;
                        avatar_finished = true;
                        reset_avatar_outbox(s);
                    } else {
                        s.avatar_queue_index = next;
                        avatar_resend = true;
                    }
                } else {
                    s.avatar_waiting_ack = false;
                    s.avatar_retry_count = s.avatar_retry_count.saturating_add(1);
                    avatar_resend = true;
                }
            }
            (
                waiting,
                need_probe,
                avatar_timed_out,
                avatar_fallback_send,
                avatar_resend,
                avatar_finished,
            )
        });

    if waiting {
        start_refresh(false);
    } else if need_probe {
        start_probe(false);
    }
    if avatar_timed_out || avatar_finished {
        push_state();
    }
    if avatar_fallback_send {
        let _ = wit_bindgen::spawn_local(async {
            send_pending_avatar().await;
        });
    }
    if avatar_resend {
        let _ = wit_bindgen::spawn_local(async {
            pump_avatar_outbox().await;
        });
    }
}

// ---------------------------------------------------------------------------
// v5 component entry points
// ---------------------------------------------------------------------------

struct Component;

impl Guest for Component {
    async fn on_load() -> Result<(), String> {
        load_mirror_settings();
        let interval = timer::set_interval(1000, TICK_PAYLOAD);
        let old = with_state(|s| {
            let old = s.interval_id.replace(interval);
            // A reload gets a fresh instance; this only guards a repeated on_load
            // while debugging so timers cannot stack.
            old
        });
        if let Some(old) = old {
            if old != interval {
                timer::clear_timer(old);
            }
        }
        start_refresh(false);
        Ok(())
    }

    async fn on_event(kind: EventType, payload: String) {
        match kind {
            EventType::Timer => {
                if timer_payload_is_tick(&payload) {
                    handle_tick();
                }
            }
            EventType::PluginMessage => handle_plugin_message(&payload),
            EventType::InterconnectMessage => handle_interconnect_message(&payload),
            EventType::DeviceAction => {
                // Disconnect, reconnect, or a different device all invalidate
                // device_addr / model / firmware. Clear them immediately and
                // re-run the device → probe → index flow; if a refresh is
                // already in flight, ask it to run one more pass when done.
                let should_start = with_state(|s| {
                    s.device_addr.clear();
                    s.model = Model::Unknown;
                    s.firmware.clear();
                    s.probing = false;
                    if s.refreshing {
                        s.refresh_again = true;
                        false
                    } else {
                        true
                    }
                });
                push_state();
                if should_start {
                    start_refresh(false);
                }
            }
            _ => {}
        }
    }

    async fn on_web_request(method: String, payload: String) -> Result<String, String> {
        match method.as_str() {
            "state.get" => Ok(snapshot_json()),
            "refresh" => {
                start_refresh(true);
                Ok(snapshot_json())
            }
            "install" => {
                let value: Value = serde_json::from_str(&payload)
                    .map_err(|error| format!("无效的安装请求：{error}"))?;
                let id = value
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| "缺少要安装的资源 id".to_string())?;
                start_install(id.to_string());
                Ok(snapshot_json())
            }
            "manager.open" => {
                dialog::open_url(OFFICIAL_MANAGER_URL);
                with_state(|s| {
                    set_message(s, "已打开官方下载页", MessageKind::Info);
                });
                push_state();
                Ok(snapshot_json())
            }
            "avatar.choose" => {
                start_avatar_choose();
                Ok(snapshot_json())
            }
            "avatar.confirm" => {
                start_avatar_confirm();
                Ok(snapshot_json())
            }
            "avatar.cancel" => {
                cancel_pending_avatar();
                Ok(snapshot_json())
            }
            "mirror.save" => {
                save_mirror_settings(&payload)?;
                Ok(snapshot_json())
            }
            "mirror.reset" => {
                reset_mirror_settings();
                Ok(snapshot_json())
            }
            "mirror.test" => {
                start_mirror_test(&payload);
                Ok(snapshot_json())
            }
            _ => Err(format!("未知方法：{method}")),
        }
    }
}

export!(Component);
