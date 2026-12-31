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
