const VERSION = 5;
const METHOD_OR_TOPIC = /^[A-Za-z0-9._:-]{1,96}$/;
const MAX_BODY_BYTES = 256 * 1024;
const encoder = new TextEncoder();
const DEFAULT_SAFE_AREA = { top: 0, right: 0, bottom: 0, left: 0 };

function normalizeSafeArea(value) {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const { top, right, bottom, left } = value;
  const isValid = (entry) => typeof entry === "number" && Number.isFinite(entry) && entry >= 0;
  if (!isValid(top) || !isValid(right) || !isValid(bottom) || !isValid(left)) return null;
  return { top, right, bottom, left };
}

function sameSafeArea(a, b) {
  return a.top === b.top && a.right === b.right && a.bottom === b.bottom && a.left === b.left;
}

function applySafeAreaCssVars(frame, insets) {
  const style = frame.document?.documentElement?.style;
  if (!style || typeof style.setProperty !== "function") return;
  style.setProperty("--astrobox-safe-area-top", `${insets.top}px`);
  style.setProperty("--astrobox-safe-area-right", `${insets.right}px`);
  style.setProperty("--astrobox-safe-area-bottom", `${insets.bottom}px`);
  style.setProperty("--astrobox-safe-area-left", `${insets.left}px`);
}

function assertName(value, label) {
  if (typeof value !== "string" || !METHOD_OR_TOPIC.test(value)) {
    throw new TypeError(`${label} must be 1–96 ASCII letters, digits, or . _ : -`);
  }
}

/** Open a bridge to the AstroBox parent of the current plugin iframe. */
export function connectAstroboxWeb({ timeoutMs = 30_000 } = {}) {
  if (typeof window === "undefined" || window.parent === window) {
    throw new Error("AstroBox Web SDK requires an embedded plugin page");
  }
  const session = window.__ASTROBOX_WEB_SESSION__;
  if (typeof session !== "string" || session.length === 0) {
    throw new Error("Missing AstroBox web session");
  }
  if (!Number.isInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 2_147_483_647) {
    throw new RangeError("timeoutMs must be a positive timer duration");
  }

  const frame = window;
  const parent = frame.parent;
  const nonce = frame.crypto.getRandomValues(new Uint32Array(2)).join("-");
  let sequence = 0;
  let closed;
  let port;
  let navigation;
  let safeArea = normalizeSafeArea(frame.__ASTROBOX_WEB_SAFE_AREA__) ?? { ...DEFAULT_SAFE_AREA };
  const safeAreaListeners = new Set();
  const pending = new Map();
  const events = new EventTarget();
  const subscriptions = new AbortController();
  applySafeAreaCssVars(frame, safeArea);
  let resolveReady;
  let rejectReady;
  const ready = new Promise((resolve, reject) => {
    resolveReady = resolve;
    rejectReady = reject;
  });
  // Callers may only use request() and never await ready directly.
  void ready.catch(() => {});
  const readyTimer = setTimeout(() => stop(new Error("AstroBox web handshake timed out")), timeoutMs);

  function wire(message) {
    return { astroboxWeb: VERSION, session, ...message };
  }

  function connect(event) {
    if (event.source !== parent || event.data?.astroboxWeb !== VERSION ||
        event.data.type !== "connect" || event.ports?.length !== 1) return;
    port = event.ports[0];
    frame.removeEventListener("message", connect);
    port.addEventListener("message", receive);
    port.start();
    try {
      port.postMessage(wire({ type: "connected" }));
    } catch (error) {
      stop(error);
    }
  }

  function takeRequest(id) {
    const request = pending.get(id);
    if (request) {
      pending.delete(id);
      clearTimeout(request.timer);
    }
    return request;
  }

  function receive(event) {
    const message = event.data;
    if (!message || message.astroboxWeb !== VERSION || message.session !== session) return;
    switch (message.type) {
      case "ready":
        clearTimeout(readyTimer);
        resolveReady();
        break;
      case "back-progress":
        if (navigation?.ready && navigation.router.getSnapshot().canGoBack &&
            Number.isFinite(message.progress) && message.progress >= 0 && message.progress <= 1) {
          navigation.preview?.(message.progress);
        }
        break;
      case "navigate-back":
        navigation?.router.navigateBack();
        break;
      case "safe-area": {
        const next = normalizeSafeArea(message.insets);
        if (!next || sameSafeArea(safeArea, next)) return;
        safeArea = next;
        applySafeAreaCssVars(frame, safeArea);
        for (const listener of [...safeAreaListeners]) {
          listener({ ...safeArea });
        }
        break;
      }
      case "response": {
        if (typeof message.ok !== "boolean" || typeof message.payload !== "string") return;
        const request = takeRequest(message.id);
        if (!request) return;
        if (!message.ok) {
          request.reject(new Error(message.payload));
          return;
        }
        try {
          request.resolve(JSON.parse(message.payload));
        } catch (cause) {
          request.reject(new Error("Invalid AstroBox response JSON", { cause }));
        }
        break;
      }
      case "event": {
        if (typeof message.topic !== "string" || !METHOD_OR_TOPIC.test(message.topic) || typeof message.payload !== "string") return;
        let data;
        try {
          data = JSON.parse(message.payload);
        } catch {
          return;
        }
        events.dispatchEvent(new MessageEvent(message.topic, { data }));
        break;
      }
    }
  }

  function stop(error) {
    if (closed) return;
    closed = error;
    frame.removeEventListener("message", connect);
    navigation?.dispose();
    port?.removeEventListener("message", receive);
    port?.close();
    safeAreaListeners.clear();
    subscriptions.abort();
    clearTimeout(readyTimer);
    rejectReady(error);
    for (const id of pending.keys()) takeRequest(id).reject(error);
  }

  frame.addEventListener("message", connect);
  try {
    // Only the initial ready travels via WindowProxy. After the transfer,
    // navigation cannot hand the established port to a replacement document.
    parent.postMessage(wire({ type: "ready" }), "*");
  } catch (error) {
    stop(error);
  }

  return {
    ready,
    bindNavigation(router, preview) {
      if (frame.__ASTROBOX_WEB_NAVIGATION__ !== true || closed) return () => {};
      navigation?.dispose();
      let last;
      const publish = () => {
        if (navigation !== binding || !binding.ready) return;
        const { current, canGoBack } = router.getSnapshot();
        const title = current.title.trim().slice(0, 120);
        if (last?.title === title && last.canGoBack === canGoBack) return;
        last = { title, canGoBack };
        port.postMessage(wire({ type: "navigation-state", title, canGoBack }));
      };
      const binding = {
        router,
        preview,
        ready: false,
        dispose() {
          if (navigation !== binding) return;
          navigation = undefined;
          preview?.(0);
          unsubscribe();
          if (binding.ready) {
            port.postMessage(wire({ type: "navigation-state", title: "", canGoBack: false }));
          }
        },
      };
      const unsubscribe = router.subscribe(publish);
      navigation = binding;
      void ready.then(() => {
        binding.ready = true;
        publish();
      }, () => {});
      return binding.dispose;
    },
    async request(method, payload = null) {
      if (closed) throw closed;
      assertName(method, "method");
      const json = JSON.stringify(payload);
      if (json === undefined) throw new TypeError("payload must be a JSON value");
      if (encoder.encode(json).byteLength > MAX_BODY_BYTES) throw new RangeError("payload exceeds 256 KiB");
      await ready;
      if (closed) throw closed;

      const id = `${nonce}:${++sequence}`;
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          takeRequest(id)?.reject(new Error(`AstroBox request timed out: ${method}`));
        }, timeoutMs);
        pending.set(id, { resolve, reject, timer });
        try {
          port.postMessage(wire({ type: "request", id, method, payload: json }));
        } catch (error) {
          takeRequest(id)?.reject(error);
        }
      });
    },
    on(topic, listener) {
      if (closed) throw closed;
      assertName(topic, "topic");
      if (typeof listener !== "function") throw new TypeError("listener must be a function");
      const receiveEvent = (event) => listener(event.data);
      events.addEventListener(topic, receiveEvent, { signal: subscriptions.signal });
      return () => events.removeEventListener(topic, receiveEvent);
    },
    getSafeArea() {
      return { ...safeArea };
    },
    onSafeAreaChange(listener) {
      if (closed) throw closed;
      if (typeof listener !== "function") throw new TypeError("listener must be a function");
      safeAreaListeners.add(listener);
      return () => safeAreaListeners.delete(listener);
    },
    close() {
      stop(new Error("AstroBox web bridge closed"));
    },
  };
}
