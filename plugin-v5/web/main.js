import { connectAstroboxWeb } from "@astrobox/plugin-v5/web";
import { createRouter } from "@astrobox/plugin-v5/navigation";

const $ = (id) => document.getElementById(id);

const els = {
  transportError: $("transportError"),
  connectionPill: $("connectionPill"),
  connectionText: $("connectionText"),
  statePanel: $("statePanel"),
  stateKicker: $("stateKicker"),
  stateTitle: $("stateTitle"),
  stateText: $("stateText"),
  stateRefresh: $("stateRefresh"),
  content: $("content"),
  refreshBtn: $("refreshBtn"),
  tabInstall: $("tabInstall"),
  tabAvatar: $("tabAvatar"),
  tabInstallCount: $("tabInstallCount"),
  deviceModel: $("deviceModel"),
  deviceAddr: $("deviceAddr"),
  deviceFirmware: $("deviceFirmware"),
  avatarImage: $("avatarImage"),
  avatarPlaceholder: $("avatarPlaceholder"),
  avatarStatus: $("avatarStatus"),
  avatarProgress: $("avatarProgress"),
  avatarProgressBar: $("avatarProgressBar"),
  avatarChoose: $("avatarChoose"),
  avatarCancel: $("avatarCancel"),
  avatarConfirm: $("avatarConfirm"),
  avatarBusyBtn: $("avatarBusyBtn"),
  progressSection: $("progressSection"),
  progressLabel: $("progressLabel"),
  progressPct: $("progressPct"),
  progressBar: $("progressBar"),
  notice: $("notice"),
  noticeText: $("noticeText"),
  optionsSection: $("optionsSection"),
  optionsCount: $("optionsCount"),
  optionsList: $("optionsList"),
  emptyState: $("emptyState"),
  emptyStateTitle: $("emptyStateTitle"),
  emptyStateText: $("emptyStateText"),
  emptyStateKicker: document.querySelector("#emptyState .state-kicker"),
  officialCard: $("officialCard"),
  officialOpen: $("officialOpen"),
  directHint: $("directHint"),
  watchfaceSummary: $("watchfaceSummary"),
  sourceMeta: $("sourceMeta"),
  optionTemplate: $("optionTemplate"),
};

/** @type {ReturnType<typeof connectAstroboxWeb> | null} */
let web = null;
/** Latest backend snapshot. */
let state = null;

function setTransportError(message) {
  els.transportError.hidden = !message;
  els.transportError.textContent = message || "";
}

function acceptState(next) {
  if (!next || typeof next !== "object") return;
  // Snapshots are revisioned in the backend. A state.changed event can race with
  // the response to the request that caused it; never let an older snapshot win.
  if (
    state &&
    Number.isFinite(next.revision) &&
    Number.isFinite(state.revision) &&
    next.revision <= state.revision
  ) {
    return;
  }
  state = next;
  render();
}

async function call(method, payload = null) {
  if (!web) return;
  try {
    const next = await web.request(method, payload);
    setTransportError("");
    acceptState(next);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    setTransportError(`操作未完成：${message}`);
  }
}

function clampPercent(value) {
  const n = Number(value);
  if (!Number.isFinite(n)) return 0;
  return Math.max(0, Math.min(100, Math.round(n)));
}

function formatBytes(bytes) {
  const n = Number(bytes);
  if (!Number.isFinite(n) || n <= 0) return "—";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function formatUpdatedAt(value) {
  if (!value) return "";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  try {
    return date.toLocaleDateString("zh-CN", {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
    });
  } catch {
    return value.slice(0, 10);
  }
}

function renderOptions(s) {
  const fragment = document.createDocumentFragment();
  const watchfaceKnown = s.watchfaceLoaded === true;
  const managerInstalled = s.managerInstalled === true;
  for (const item of s.items) {
    const card = els.optionTemplate.content.firstElementChild.cloneNode(true);
    card.dataset.id = item.id;
    card.classList.toggle("is-busy", Boolean(item.busy));
    card.querySelector(".option-name").textContent = item.name || "未命名资源";
    card.querySelector(".option-meta").textContent =
      `v${item.version || "—"} · ${formatBytes(item.size)}`;
    card.querySelector(".option-desc").textContent = item.description || "暂无说明";
    const isCanopus = item.kind === "canopus";
    card.querySelector('[data-icon="box"]').hidden = isCanopus;
    card.querySelector('[data-icon="link"]').hidden = !isCanopus;

    const kind = card.querySelector(".option-kind");
    let kindLabel;
    if (item.kind === "canopus") kindLabel = "直装模块";
    else if (item.isManager) kindLabel = "激活表盘";
    else if (item.kind === "watchface") kindLabel = "安装表盘";
    else kindLabel = "其他资源";
    if (item.installed) kindLabel += item.current ? " · 当前" : " · 已安装";
    kind.textContent = kindLabel;
    kind.dataset.direct = String(item.kind === "canopus");

    const button = card.querySelector('[data-action="install"]');
    let label = item.kind === "canopus" ? "直接安装" : "安装表盘";
    let disabled = false;
    let title = `安装 ${item.name || ""}`;

    if (item.busy) {
      label = "处理中…";
      disabled = true;
      title = "当前资源正在处理";
    } else if (s.install.active) {
      label = "请稍候";
      disabled = true;
      title = "已有安装任务正在进行";
    } else if (s.avatar.busy) {
      label = "请稍候";
      disabled = true;
      title = "头像上传进行中";
    } else if (item.compat === "mismatch") {
      label = "固件不匹配";
      disabled = true;
      title = `该资源未适配当前固件 ${s.device.firmware || ""}`.trim();
    } else if (item.compat === "needFirmware") {
      label = "读取固件中…";
      disabled = true;
      title = "正在读取手环固件版本";
    } else if (!s.connected) {
      label = "未连接";
      disabled = true;
    }
    if (!disabled && watchfaceKnown && isCanopus && !managerInstalled) {
      label = s.device.modelKey === "xiaomi-band-9" ? "先装管理器" : "去装管理器";
      title = "尚未安装 Canopus 管理器，点击后先处理管理器";
    } else if (!disabled && item.installed) {
      label = "重新安装";
      title = item.isManager
        ? "重新安装 Canopus 管理器表盘"
        : "AstroLink 已确认安装，点击可重新安装";
    }

    button.textContent = label;
    button.disabled = disabled;
    button.title = title;
    button.setAttribute("aria-label", title);
    fragment.append(card);
  }
  els.optionsList.replaceChildren(fragment);

  const total = s.items.length + (s.official ? 1 : 0);
  els.optionsCount.textContent = total > 0 ? `${total} 项` : "";
  els.tabInstallCount.textContent = total > 0 ? String(total) : "";
  els.tabInstallCount.hidden = total === 0;
  els.officialCard.hidden = !s.official;

  const hasCanopus = s.items.some((item) => item.kind === "canopus");
  els.directHint.hidden = !hasCanopus;

  const empty = total === 0;
  els.emptyState.hidden = !empty;
  if (empty) {
    if (!s.loaded || s.refreshing) {
      els.emptyStateKicker.textContent = "在线源";
      els.emptyStateTitle.textContent = "正在加载在线源…";
      els.emptyStateText.textContent = "正在获取最新资源列表与手环固件。";
    } else {
      els.emptyStateKicker.textContent = "在线源";
      els.emptyStateTitle.textContent = "暂无可用资源";
      els.emptyStateText.textContent = "请确认机型与固件版本后重试。";
    }
  }
}

function renderWatchfaces(s) {
  if (!s.watchfaceLoaded) {
    if (s.watchfaceError) {
      els.watchfaceSummary.textContent = `读取表盘列表失败：${s.watchfaceError}`;
      els.watchfaceSummary.hidden = false;
    } else {
      els.watchfaceSummary.hidden = true;
    }
    return;
  }
  const faces = Array.isArray(s.watchfaces) ? s.watchfaces : [];
  if (faces.length === 0) {
    els.watchfaceSummary.textContent = "表盘列表：未读取到表盘";
  } else {
    els.watchfaceSummary.textContent =
      `表盘列表（${faces.length}）：` +
      faces
        .map((face) => `${face.name || face.id}${face.isCurrent ? "（当前）" : ""}`)
        .join("、");
  }
  els.watchfaceSummary.hidden = false;
}

function renderDevice(s) {
  const device = s.device || {};
  els.deviceModel.textContent = device.modelLabel || device.name || "未知设备";
  els.deviceAddr.textContent = device.addr || "";
  els.deviceAddr.title = device.addr || "";
  if (device.firmware) {
    els.deviceFirmware.textContent = `固件 ${device.firmware}`;
    els.deviceFirmware.dataset.empty = "false";
  } else {
    els.deviceFirmware.textContent = "读取固件中…";
    els.deviceFirmware.dataset.empty = "true";
  }
  els.refreshBtn.disabled = Boolean(s.refreshing || s.install.active || s.avatar.busy);
  els.refreshBtn.classList.toggle("is-spinning", Boolean(s.refreshing));
  els.refreshBtn.setAttribute("aria-label", s.refreshing ? "正在刷新设备" : "刷新设备");
  els.refreshBtn.title = s.refreshing ? "正在刷新设备" : "刷新设备";
}

function renderAvatar(s) {
  const avatar = s.avatar;
  els.avatarStatus.textContent = avatar.status;
  els.avatarStatus.dataset.error = String(Boolean(avatar.error));
  const success =
    !avatar.error &&
    (avatar.status.startsWith("头像已发送") || avatar.status.includes("查看结果"));
  els.avatarStatus.dataset.success = String(success);

  if (avatar.preview) {
    els.avatarImage.src = avatar.preview;
    els.avatarImage.hidden = false;
    els.avatarPlaceholder.hidden = true;
  } else {
    els.avatarImage.removeAttribute("src");
    els.avatarImage.hidden = true;
    els.avatarPlaceholder.hidden = false;
  }

  const hasAvatarProgress =
    typeof avatar.progress === "number" && Number.isFinite(avatar.progress);
  els.avatarProgress.hidden = !hasAvatarProgress;
  if (hasAvatarProgress) {
    els.avatarProgressBar.style.width = `${clampPercent(avatar.progress * 100)}%`;
  }

  const busy = Boolean(avatar.busy);
  els.avatarBusyBtn.hidden = !busy;
  els.avatarBusyBtn.textContent = avatar.waitingReady ? "等待手环…" : "处理中…";
  els.avatarChoose.hidden = busy || Boolean(avatar.hasPending);
  els.avatarCancel.hidden = busy || !avatar.hasPending;
  els.avatarConfirm.hidden = busy || !avatar.hasPending;

  const blockedByInstall = Boolean(s.install.active);
  els.avatarChoose.disabled = blockedByInstall || busy;
  els.avatarCancel.disabled = busy;
  els.avatarConfirm.disabled = blockedByInstall || busy;
}

function renderProgress(s) {
  const install = s.install || {};
  const hasProgress =
    typeof install.progress === "number" && Number.isFinite(install.progress);
  els.progressSection.hidden = !hasProgress;
  if (!hasProgress) return;
  const pct = clampPercent(install.progress * 100);
  els.progressLabel.textContent = install.progressLabel || "安装进度";
  els.progressPct.textContent = `${pct}%`;
  els.progressBar.firstElementChild.style.width = `${pct}%`;
  els.progressBar.setAttribute("aria-valuenow", String(pct));
}

function renderFooter(s) {
  const source = s.source || {};
  const parts = [];
  if (source.name) parts.push(source.name);
  const updated = formatUpdatedAt(source.updatedAt);
  if (updated) parts.push(`更新于 ${updated}`);
  els.sourceMeta.textContent = parts.length ? parts.join(" · ") : "在线源尚未加载";
}

function render() {
  const s = state;
  if (!s) return;

  const connected = Boolean(s.connected);
  els.connectionPill.dataset.connected = String(connected);
  els.connectionText.textContent = !s.loaded ? "读取中" : connected ? "已连接" : "未连接";
  els.statePanel.hidden = connected;
  els.content.hidden = !connected;

  if (!connected) {
    els.statePanel.dataset.loading = s.loaded ? "false" : "true";
    els.stateKicker.textContent = s.loaded ? "设备状态" : "正在连接";
    els.stateTitle.textContent = s.loaded ? "未连接手环" : "正在读取设备…";
    els.stateText.textContent =
      s.message || "在 AstroBox 连接手环后，这里会自动刷新。";
    els.stateRefresh.hidden = false;
    els.stateRefresh.disabled = Boolean(s.refreshing);
    els.stateRefresh.textContent = s.refreshing ? "刷新中…" : "刷新";
    return;
  }

  renderDevice(s);
  renderWatchfaces(s);
  renderAvatar(s);
  renderProgress(s);

  const message = (s.message || "").trim();
  els.notice.hidden = message.length === 0;
  if (message.length > 0) {
    els.notice.dataset.kind = s.messageKind || "muted";
    els.noticeText.textContent = message;
  }

  renderOptions(s);
  renderFooter(s);
}

function bindEvents() {
  els.refreshBtn.addEventListener("click", () => call("refresh"));
  els.stateRefresh.addEventListener("click", () => call("refresh"));
  els.avatarChoose.addEventListener("click", () => call("avatar.choose"));
  els.avatarCancel.addEventListener("click", () => call("avatar.cancel"));
  els.avatarConfirm.addEventListener("click", () => call("avatar.confirm"));
  els.officialOpen.addEventListener("click", () => call("manager.open"));
  els.optionsList.addEventListener("click", (event) => {
    const target = event.target instanceof Element ? event.target : null;
    const button = target ? target.closest('button[data-action="install"]') : null;
    if (!button || button.disabled) return;
    const card = button.closest("[data-id]");
    if (card && card.dataset.id) {
      call("install", { id: card.dataset.id });
    }
  });

  const tabs = [els.tabInstall, els.tabAvatar];
  const selectTab = (tab) => {
    for (const current of tabs) {
      const active = current === tab;
      current.classList.toggle("is-active", active);
      current.setAttribute("aria-selected", String(active));
      current.tabIndex = active ? 0 : -1;
      const panel = $(current.getAttribute("aria-controls"));
      if (panel) panel.hidden = !active;
    }
  };
  for (const tab of tabs) {
    tab.addEventListener("click", () => selectTab(tab));
    tab.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      event.preventDefault();
      const index = tabs.indexOf(tab);
      const next = tabs[(index + (event.key === "ArrowRight" ? 1 : tabs.length - 1)) % tabs.length];
      next.focus();
      selectTab(next);
    });
  }
  selectTab(els.tabInstall);
}

function showBridgeUnavailable(detail) {
  els.statePanel.hidden = false;
  els.content.hidden = true;
  els.statePanel.dataset.loading = "false";
  els.stateKicker.textContent = "连接提示";
  els.stateTitle.textContent = "请在 AstroBox 中打开";
  els.stateText.textContent =
    "这个页面需要 AstroBox 的插件页面桥接。请将 .abp 导入支持 API Level 5 的 AstroBox，再在插件页打开。";
  els.stateRefresh.hidden = true;
  els.connectionText.textContent = "未连接";
  setTransportError(detail || "缺少 AstroBox 页面桥接");
}

async function start() {
  bindEvents();
  try {
    web = connectAstroboxWeb({ timeoutMs: 30_000 });
  } catch (error) {
    showBridgeUnavailable(error instanceof Error ? error.message : String(error));
    return;
  }

  const router = createRouter({
    initialRoute: "home",
    routes: { home: { title: "环聊同步器" } },
  });
  try {
    web.bindNavigation(router);
  } catch {
    // Navigation is an enhancement; the host top bar still closes the plugin.
  }

  web.on("state.changed", (next) => {
    setTransportError("");
    acceptState(next);
  });

  try {
    const snapshot = await web.request("state.get");
    setTransportError("");
    acceptState(snapshot);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (!state) {
      els.stateKicker.textContent = "连接提示";
      els.stateTitle.textContent = "无法连接 AstroBox";
      els.stateText.textContent = "页面桥接没有完成握手，请关闭插件后重试。";
      els.stateRefresh.hidden = true;
    }
    setTransportError(`连接失败：${message}`);
  }
}

window.addEventListener("pagehide", () => {
  try {
    web?.close();
  } catch {
    // The host already tore the iframe down.
  }
}, { once: true });

void start();
