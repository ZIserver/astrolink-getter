(() => {
  "use strict";
  const session = "mock-session";
  const iframe = document.getElementById("frame");
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  let port = null;
  let state = null;
  let revision = 0;
  let previewDataUrl = "";
  let initialItems = [];

  async function init() {
    state = await (await fetch("/initial-state.json")).json();
    previewDataUrl = await (await fetch("/avatar-preview.txt")).text();
    revision = state.revision || 0;
    initialItems = JSON.parse(JSON.stringify(state.items));
    iframe.src = "/plugin.html";
  }

  function snap() {
    state.revision = ++revision;
    return JSON.parse(JSON.stringify(state));
  }

  function post(message) {
    if (!port) return;
    port.postMessage({ astroboxWeb: 5, session, ...message });
  }

  function sendState() {
    post({ type: "event", topic: "state.changed", payload: JSON.stringify(snap()) });
  }

  function reply(message, value) {
    post({ type: "response", id: message.id, ok: true, payload: JSON.stringify(value) });
  }

  function reject(message, text) {
    post({ type: "response", id: message.id, ok: false, payload: text });
  }

  const later = (ms, fn) => setTimeout(fn, ms);
  const itemById = (id) => state.items.find((item) => item.id === id);

  function resetInstall() {
    state.install = {
      active: false,
      itemId: null,
      progress: null,
      progressLabel: "",
      queueTaskId: null,
    };
    for (const item of state.items) item.busy = false;
  }

  function finishInstall() {
    state.install.active = false;
    state.install.itemId = null;
    state.install.queueTaskId = null;
    for (const item of state.items) item.busy = false;
  }

  function simulateCanopus(item) {
    later(120, () => {
      state.message = `正在下载 ${item.name} 的 .canopus…`;
      state.messageKind = "info";
      sendState();
    });
    later(360, () => {
      state.message = "";
      state.messageKind = "muted";
      state.install.progress = 0.04;
      state.install.progressLabel = "正在送入 AstroBox 安装队列…";
      sendState();
    });
    later(680, () => {
      state.install.progress = 0;
      state.install.progressLabel = "已加入 AstroBox 安装队列，等待开始…";
      state.install.queueTaskId = "task-canopus-1";
      sendState();
    });
    later(1060, () => {
      state.install.progress = 0.33;
      state.install.progressLabel = "AstroBox 正在安装模块…";
      sendState();
    });
    later(1750, () => {
      state.install.progress = 1;
      state.install.progressLabel = "安装完成";
      finishInstall();
      state.message =
        "AstroLink 已直接安装（未使用模块安装表盘）。请打开 Canopus 管理器 → 模块 → 启用，重启手环后再切回管理器激活表盘点 Run。";
      state.messageKind = "success";
      sendState();
    });
  }

  function simulateManager(item) {
    later(140, () => {
      state.message = `正在下载 ${item.name} 的安装表盘…`;
      state.messageKind = "info";
      sendState();
    });
    later(420, () => {
      state.message = "";
      state.messageKind = "muted";
      state.install.progress = 0;
      state.install.progressLabel = "正在写入 Canopus 安装表盘";
      sendState();
    });
    later(800, () => {
      state.install.progress = 0.5;
      sendState();
    });
    later(1400, () => {
      state.install.progress = 1;
      state.install.progressLabel = "安装完成";
      finishInstall();
      state.message = "已切换到 Canopus 安装表盘，请在表盘运行「Run」。";
      state.messageKind = "success";
      sendState();
    });
  }

  function simulateAvatarChoose() {
    state.avatar.busy = true;
    state.avatar.progress = null;
    state.avatar.status = "请选择 PNG / JPEG 图片";
    state.avatar.error = false;
    sendState();
    later(320, () => {
      state.avatar.busy = false;
      state.avatar.status = "已选择图片 · 1 KB · 点击「确认上传」后发送";
      state.avatar.preview = previewDataUrl;
      state.avatar.hasPending = true;
      state.avatar.error = false;
      state.avatar.waitingReady = false;
      sendState();
    });
  }

  function simulateAvatarConfirm() {
    state.avatar.busy = true;
    state.avatar.progress = 0.02;
    state.avatar.status = "已打开手环同步页面，等待手环确认…";
    state.avatar.error = false;
    state.avatar.waitingReady = true;
    sendState();
    later(380, () => {
      state.avatar.waitingReady = false;
      state.avatar.progress = 0.12;
      state.avatar.status = "手环同步页面已就绪，正在发送头像…";
      sendState();
    });
    later(760, () => {
      state.avatar.progress = 0.55;
      state.avatar.status = "正在发送头像… 2/4";
      sendState();
    });
    later(1200, () => {
      state.avatar.progress = 0.92;
      state.avatar.status = "正在确认头像同步…";
      sendState();
    });
    later(1550, () => {
      state.avatar.busy = false;
      state.avatar.progress = null;
      state.avatar.hasPending = false;
      state.avatar.status = "头像已发送，请在手环同步页面查看结果。";
      state.avatar.error = false;
      state.avatar.waitingReady = false;
      sendState();
    });
  }

  function handleRequest(message) {
    let payload = null;
    try {
      payload = message.payload ? JSON.parse(message.payload) : null;
    } catch {
      reject(message, "bad payload");
      return;
    }
    switch (message.method) {
      case "state.get":
        reply(message, snap());
        break;
      case "refresh": {
        state.refreshing = true;
        state.message = "正在刷新设备与在线源…";
        state.messageKind = "info";
        reply(message, snap());
        later(600, () => {
          state.refreshing = false;
          state.message = "";
          state.messageKind = "muted";
          sendState();
        });
        break;
      }
      case "install": {
        if (state.install.active) {
          state.message = "已有安装任务正在进行，请稍候";
          state.messageKind = "info";
          reply(message, snap());
          break;
        }
        const item = itemById(payload && payload.id);
        if (!item) {
          state.message = "找不到这个资源，请刷新后重试";
          state.messageKind = "error";
          reply(message, snap());
          break;
        }
        state.install = {
          active: true,
          itemId: item.id,
          progress: null,
          progressLabel: "",
          queueTaskId: null,
        };
        state.message = "";
        state.messageKind = "muted";
        item.busy = true;
        reply(message, snap());
        if (item.kind === "canopus") simulateCanopus(item);
        else simulateManager(item);
        break;
      }
      case "avatar.choose": {
        reply(message, snap());
        simulateAvatarChoose();
        break;
      }
      case "avatar.confirm": {
        if (!state.avatar.hasPending) {
          state.avatar.status = "请先选择头像";
          state.avatar.error = false;
          reply(message, snap());
          break;
        }
        reply(message, snap());
        simulateAvatarConfirm();
        break;
      }
      case "avatar.cancel": {
        state.avatar.hasPending = false;
        state.avatar.preview = null;
        state.avatar.progress = null;
        state.avatar.status = "已取消上传";
        state.avatar.error = false;
        reply(message, snap());
        break;
      }
      case "manager.open": {
        state.message = "已打开官方下载页";
        state.messageKind = "info";
        reply(message, snap());
        break;
      }
      case "mirror.save": {
        const RAW_REPO_URL = "https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/";
        const selected = String(payload?.selected || "auto").trim();
        const customUrlRaw = String(payload?.customUrl || "").trim();
        const fallback = payload?.fallback !== false;
        let normalizedCustom = "";
        if (customUrlRaw) {
          let scheme = "";
          let rest = "";
          if (/^https:\/\//i.test(customUrlRaw)) {
            scheme = "https://";
            rest = customUrlRaw.slice(8);
          } else if (/^http:\/\//i.test(customUrlRaw)) {
            scheme = "http://";
            rest = customUrlRaw.slice(7);
          } else if (customUrlRaw.includes("://")) {
            reject(message, "镜像源地址必须以 https:// 或 http:// 开头");
            break;
          } else {
            const hostOnly = customUrlRaw.split("/")[0].split(":")[0];
            if (!hostOnly.includes(".") && hostOnly.toLowerCase() !== "localhost") {
              reject(message, "镜像源地址必须以 https:// 或 http:// 开头，或填写有效域名");
              break;
            }
            scheme = "https://";
            rest = customUrlRaw;
          }
          const slash = rest.indexOf("/");
          const authority = slash === -1 ? rest : rest.slice(0, slash);
          const restPath = slash === -1 ? "" : rest.slice(slash + 1);
          if (!authority || authority.includes("@") || /[?#\s]/.test(customUrlRaw)) {
            reject(message, "镜像源地址格式无效");
            break;
          }
          normalizedCustom = restPath.replace(/^\/+|\/+$/g, "")
            ? `${scheme}${authority}/${restPath}${restPath.endsWith("/") ? "" : "/"}`
            : `${scheme}${authority}/${RAW_REPO_URL}`;
        }
        if (selected === "custom" && !normalizedCustom) {
          reject(message, "选择自定义镜像源时必须填写地址");
          break;
        }
        const preset = state.mirror.options.find((item) => item.id === selected);
        if (selected !== "auto" && selected !== "custom" && !preset) {
          reject(message, "未知的镜像源选项");
          break;
        }
        state.mirror.selected = selected;
        state.mirror.customUrl = normalizedCustom;
        state.mirror.fallback = fallback;
        state.mirror.notice = "已保存镜像源设置，正在更新在线源…";
        state.mirror.noticeKind = "success";
        reply(message, snap());
        later(220, () => {
          const active = preset
            ? preset
            : selected === "custom"
              ? { id: "custom", label: "自定义镜像源", url: normalizedCustom }
              : state.mirror.options[0];
          state.mirror.activeIndexId = active.id;
          state.mirror.activeIndexLabel = active.label;
          state.mirror.activeIndexUrl = active.url;
          state.mirror.notice = "已切换并刷新在线源";
          state.mirror.noticeKind = "success";
          sendState();
        });
        break;
      }
      case "mirror.reset": {
        state.mirror.selected = "auto";
        state.mirror.customUrl = "";
        state.mirror.fallback = true;
        state.mirror.results = {};
        state.mirror.activeIndexId = state.mirror.options[0].id;
        state.mirror.activeIndexLabel = state.mirror.options[0].label;
        state.mirror.activeIndexUrl = state.mirror.options[0].url;
        state.mirror.notice = "已恢复默认镜像源顺序，正在更新在线源…";
        state.mirror.noticeKind = "success";
        reply(message, snap());
        later(180, () => {
          state.mirror.notice = "已切换并刷新在线源";
          state.mirror.noticeKind = "success";
          sendState();
        });
        break;
      }
      case "mirror.test": {
        const targets = [...state.mirror.options.map((o) => o.id)];
        const customUrlRaw = String(payload?.customUrl || "").trim();
        if (/^https?:\/\/[^/\s@?#]+/i.test(customUrlRaw)) targets.push("custom");
        state.mirror.testing = true;
        state.mirror.testingId = targets[0] || null;
        state.mirror.results = {};
        state.mirror.notice = "正在测试镜像源连通性…";
        state.mirror.noticeKind = "info";
        reply(message, snap());
        targets.forEach((id, index) => {
          later(120 * (index + 1), () => {
            state.mirror.results[id] =
              id === "github-raw"
                ? { ok: false, latencyMs: 5000, detail: "HTTP 504" }
                : { ok: true, latencyMs: 120 + index * 45, detail: "可用 · 6 项" };
            if (index + 1 < targets.length) {
              state.mirror.testingId = targets[index + 1];
            } else {
              state.mirror.testing = false;
              state.mirror.testingId = null;
              const okCount = Object.values(state.mirror.results).filter((r) => r.ok).length;
              state.mirror.notice = `测试完成：${okCount}/${targets.length} 个镜像可用`;
              state.mirror.noticeKind = "success";
            }
            sendState();
          });
        });
        break;
      }
      default:
        reject(message, `unknown method ${message.method}`);
    }
  }

  function handlePortMessage(event) {
    const message = event.data;
    if (!message || message.astroboxWeb !== 5 || message.session !== session) return;
    if (message.type === "connected") {
      post({ type: "ready" });
      return;
    }
    if (message.type === "navigation-state") {
      window.__lastNavigation = message;
      return;
    }
    if (message.type === "request") {
      handleRequest(message);
    }
  }

  window.addEventListener("message", (event) => {
    const data = event.data;
    if (event.source !== iframe.contentWindow || !data || data.astroboxWeb !== 5) return;
    if (data.type !== "ready" || data.session !== session || port) return;
    const channel = new MessageChannel();
    port = channel.port1;
    port.onmessage = handlePortMessage;
    iframe.contentWindow.postMessage({ astroboxWeb: 5, type: "connect" }, "*", [channel.port2]);
  });

  window.__mock = {
    isStateLoaded: () => state !== null && port !== null,
    getState: () => JSON.parse(JSON.stringify(state)),
    goOffline() {
      state.connected = false;
      state.loaded = true;
      state.refreshing = false;
      state.items = [];
      state.message = "在 AstroBox 连接手环后，这里会自动刷新。";
      state.messageKind = "muted";
      state.install = {
        active: false,
        itemId: null,
        progress: null,
        progressLabel: "",
        queueTaskId: null,
      };
      sendState();
    },
    goOnline() {
      state.connected = true;
      state.loaded = true;
      state.refreshing = false;
      state.items = JSON.parse(JSON.stringify(initialItems));
      state.message = "";
      state.messageKind = "muted";
      sendState();
    },
    async wait(ms) {
      await sleep(ms);
    },
  };

  void init();
})();
