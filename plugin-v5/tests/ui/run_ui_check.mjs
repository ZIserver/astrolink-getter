import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
import { chromium } from "playwright-core";

const here = path.dirname(fileURLToPath(import.meta.url));
const project = path.resolve(here, "../..");
const abp = process.argv[2] || path.join(project, "dist", "astrolink-getter-v5-0.2.4.abp");
const chrome =
  process.env.CHROME_PATH ||
  [
    "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
  ].find((candidate) => fs.existsSync(candidate));
if (!chrome) {
  console.error("Set CHROME_PATH to a Chrome/Edge executable for the Playwright UI check.");
  process.exit(2);
}
const out = process.env.UI_CHECK_OUT || path.join(here, "shots");
fs.mkdirSync(out, { recursive: true });

// Extract the already-built single-file page from the .abp, exactly as the host
// would load it, without running Vite again.
const pluginHtmlPath = path.join(here, "plugin.html");
const extract = [
  "import sys, zipfile",
  "z = zipfile.ZipFile(sys.argv[1])",
  "open(sys.argv[2], 'wb').write(z.read('index.html'))",
].join("\n");
execFileSync("python", ["-c", extract, abp, pluginHtmlPath], { stdio: "inherit" });
const pluginHtml = fs.readFileSync(pluginHtmlPath);
console.log("extracted web_entry:", pluginHtml.length, "bytes");

const fixture = JSON.parse(
  fs.readFileSync(path.join(project, "core/tests/fixtures/index.json"), "utf8"),
);
const band9 = fixture.items.filter((item) => item.models.includes("xiaomi-band-9"));
const items = band9.map((item) => ({
  id: item.id,
  name: item.name,
  kind: item.type,
  description: item.description,
  version: item.version,
  size: item.size,
  hash: item.sha256,
  targets: item.targets || [],
  compat:
    (item.targets || []).length === 0 ||
    (item.targets || []).includes("xiaomi-band-9-3.1.35")
      ? "ok"
      : "mismatch",
  isManager: item.id === "canopus_manager",
  installed: item.id === "canopus_manager",
  current: item.id === "canopus_manager",
  busy: false,
}));

const initialState = {
  revision: 1,
  loaded: true,
  connected: true,
  refreshing: false,
  device: {
    name: "Xiaomi Smart Band 9",
    addr: "A1:B2:C3:D4:E5:F6",
    modelKey: "xiaomi-band-9",
    modelLabel: "小米手环 9 / NFC",
    firmware: "3.1.35",
  },
  items,
  compatibleCount: items.filter((item) => item.compat === "ok").length,
  watchfaceLoaded: true,
  watchfaceError: "",
  managerInstalled: true,
  watchfaces: [
    { id: "canopus_manager", name: "Canopus 管理器", isCurrent: true },
    { id: "stock_face", name: "默认表盘", isCurrent: false },
  ],
  confirmedModules: [],
  official: false,
  officialManagerUrl: fixture.officialManagerUrl || "",
  message: "",
  messageKind: "muted",
  install: {
    active: false,
    itemId: null,
    progress: null,
    progressLabel: "",
    queueTaskId: null,
  },
  avatar: {
    busy: false,
    progress: null,
    status: "选择图片并确认后，手环会自动进入头像同步页面。",
    error: false,
    preview: null,
    hasPending: false,
    waitingReady: false,
  },
  source: {
    name: fixture.name || "Canopus 魔改资源源",
    updatedAt: fixture.updatedAt || "",
    itemCount: fixture.items.length,
  },
  mirror: {
    selected: "auto",
    customUrl: "",
    fallback: true,
    activeIndexId: "github-pages",
    activeIndexLabel: "GitHub Pages",
    activeIndexUrl: "https://ziserver.github.io/astrolink-getter/",
    lastDownloadId: "github-pages",
    lastDownloadLabel: "GitHub Pages",
    lastDownloadUrl: "https://ziserver.github.io/astrolink-getter/",
    testing: false,
    testingId: null,
    storageOk: true,
    storageError: "",
    notice: "",
    noticeKind: "muted",
    options: [
      { id: "github-pages", label: "GitHub Pages", note: "默认源", url: "https://ziserver.github.io/astrolink-getter/" },
      { id: "gh-proxy-org", label: "GH-Proxy.org", note: "AstroBox 同款", url: "https://gh-proxy.org/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/" },
      { id: "gh-proxy-com", label: "GH-Proxy.com", note: "AstroBox 同款", url: "https://gh-proxy.com/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/" },
      { id: "gh-proxy-cdn", label: "GH-Proxy CDN", note: "高速节点", url: "https://cdn.gh-proxy.org/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/" },
      { id: "jsdelivr-quantil", label: "jsDelivr Quantil", note: "国内 CDN", url: "https://quantil.jsdelivr.net/gh/ZIserver/astrolink-getter@main/" },
      { id: "jsdelivr-fastly", label: "jsDelivr Fastly", note: "CDN 加速", url: "https://fastly.jsdelivr.net/gh/ZIserver/astrolink-getter@main/" },
      { id: "jsdelivr-gcore", label: "jsDelivr GCore", note: "CDN 备用", url: "https://gcore.jsdelivr.net/gh/ZIserver/astrolink-getter@main/" },
      { id: "ghproxy", label: "GHProxy.net", note: "GitHub 代理", url: "https://ghproxy.net/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/" },
      { id: "github-raw", label: "GitHub Raw", note: "直连仓库", url: "https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/" },
    ],
    results: {},
  },
};
const icon = fs.readFileSync(path.join(project, "icon.png"));
const previewDataUrl = "data:image/png;base64," + icon.toString("base64");

const parentHtml = fs.readFileSync(path.join(here, "parent.html"));
const mockJs = fs.readFileSync(path.join(here, "mock-parent.js"));
const mime = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
};

const server = http.createServer((req, res) => {
  const url = new URL(req.url, "http://127.0.0.1");
  const routes = {
    "/": ["text/html; charset=utf-8", parentHtml],
    "/parent": ["text/html; charset=utf-8", parentHtml],
    "/plugin.html": ["text/html; charset=utf-8", pluginHtml],
    "/mock-parent.js": ["text/javascript; charset=utf-8", mockJs],
    "/initial-state.json": ["application/json; charset=utf-8", Buffer.from(JSON.stringify(initialState))],
    "/avatar-preview.txt": ["text/plain; charset=utf-8", Buffer.from(previewDataUrl)],
  };
  const hit = routes[url.pathname];
  if (!hit) {
    if (url.pathname === "/favicon.ico") {
      res.writeHead(204).end();
      return;
    }
    res.writeHead(404).end("not found");
    return;
  }
  res.writeHead(200, { "Content-Type": hit[0], "Cache-Control": "no-store" });
  res.end(hit[1]);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = server.address().port;
const base = `http://127.0.0.1:${port}`;

const browser = await chromium.launch({ executablePath: chrome, headless: true });
const context = await browser.newContext({
  viewport: { width: 880, height: 1230 },
  colorScheme: "dark",
  deviceScaleFactor: 1,
});
await context.addInitScript(
  ({ session, safe }) => {
    window.__ASTROBOX_WEB_SESSION__ = session;
    window.__ASTROBOX_WEB_SAFE_AREA__ = safe;
    window.__ASTROBOX_WEB_NAVIGATION__ = true;
  },
  { session: "mock-session", safe: { top: 48, right: 0, bottom: 16, left: 0 } },
);

const page = await context.newPage();
const pageErrors = [];
const consoleErrors = [];
page.on("pageerror", (error) => pageErrors.push(String(error)));
page.on("console", (message) => {
  if (message.type() === "error") consoleErrors.push(message.text());
});

const checks = [];
function check(name, condition, detail = "") {
  checks.push({ name, ok: Boolean(condition), detail });
  console.log(`${condition ? "PASS" : "FAIL"}  ${name}${detail ? " :: " + detail : ""}`);
}
async function waitFor(fn, timeout = 5000, label = "condition") {
  const start = Date.now();
  while (Date.now() - start < timeout) {
    if (await fn()) return;
    await page.waitForTimeout(60);
  }
  throw new Error(`timed out waiting for ${label}`);
}
const frame = () => page.frameLocator("#frame");
const text = async (selector) => (await frame().locator(selector).textContent()) ?? "";
async function waitText(selector, expected, timeout = 6000) {
  await waitFor(
    async () => (await text(selector)).includes(expected),
    timeout,
    `${selector} includes ${expected}`,
  );
}

await page.goto(`${base}/parent`, { waitUntil: "domcontentloaded" });
await waitFor(
  async () => {
    try {
      return await page.evaluate(() => window.__mock?.isStateLoaded?.() === true);
    } catch {
      return false;
    }
  },
  5000,
  "mock bridge state",
);
await waitText("#connectionText", "已连接");

check("device model rendered", (await text("#deviceModel")) === "小米手环 9 / NFC", await text("#deviceModel"));
const logoInfo = await frame().locator("#brandLogo").evaluate((img) => ({
  complete: img.complete,
  naturalWidth: img.naturalWidth,
  inlinePng: img.getAttribute("src")?.startsWith("data:image/png;base64,") || false,
}));
check("brand logo uses inlined icon.png", logoInfo.complete && logoInfo.naturalWidth > 0 && logoInfo.inlinePng, JSON.stringify(logoInfo));
check("firmware rendered", (await text("#deviceFirmware")).includes("3.1.35"), await text("#deviceFirmware"));
check("options count rendered", (await text("#optionsCount")).includes("2 项"), await text("#optionsCount"));
const installButtons = await frame().locator('[data-action="install"]').allTextContents();
check(
  "install buttons distinguish direct canopus from manager watchface",
  JSON.stringify(installButtons) === JSON.stringify(["重新安装", "直接安装"]),
  JSON.stringify(installButtons),
);
check("watchface list is shown from actual host data", (await text("#watchfaceSummary")).includes("表盘列表（2）"), await text("#watchfaceSummary"));
check("direct install hint visible", await frame().locator("#directHint").isVisible());
const nav = await page.evaluate(() => window.__lastNavigation || null);
check("v5 navigation title sent to host", nav && nav.title === "环聊同步器", JSON.stringify(nav));
const paddingTop = await frame().locator("#app").evaluate((el) => getComputedStyle(el).paddingTop);
check("safe-area top inset is applied", paddingTop === "72px", paddingTop);
check("page has no horizontal overflow", await frame().locator("body").evaluate((el) => el.scrollWidth <= window.innerWidth), `width ${await frame().locator("body").evaluate((el) => el.scrollWidth)}`);
check("no page errors on first render", pageErrors.length === 0, pageErrors.join(" | "));
check("no console errors on first render", consoleErrors.length === 0, consoleErrors.join(" | "));
await page.screenshot({ path: path.join(out, "01-connected-dark.png") });
console.log("saved 01-connected-dark.png");

// Top-level tabs split the two separate jobs: install and avatar.
await frame().locator("#tabAvatar").click();
await waitFor(async () => await frame().locator("#panelAvatar").isVisible(), 2000, "avatar tab");
check("avatar tab switches panels", await frame().locator("#panelAvatar").isVisible());
check("install panel hidden on avatar tab", !(await frame().locator("#panelInstall").isVisible()));
await frame().locator("#tabInstall").click();
await waitFor(async () => await frame().locator("#panelInstall").isVisible(), 2000, "install tab");
check("install tab returns to options", await frame().locator("#panelInstall").isVisible());

// Direct canopus install via mocked queue.task-equivalent progress snapshots.
await frame().locator('[data-action="install"]').filter({ hasText: "直接安装" }).click();
await waitText("#progressLabel", "AstroBox 正在安装模块…");
check("queue progress card appears", await frame().locator("#progressSection").isVisible());
check("queue progress percent updates", (await text("#progressPct")).endsWith("%"), await text("#progressPct"));
await page.screenshot({ path: path.join(out, "02-direct-installing.png") });
console.log("saved 02-direct-installing.png");
await waitText("#noticeText", "已直接安装", 7000);
check("direct install reaches success message", (await text("#noticeText")).includes("未使用模块安装表盘"), await text("#noticeText"));
check("success progress is 100%", (await text("#progressPct")) === "100%", await text("#progressPct"));
check("success notice styled as success", (await frame().locator("#notice").getAttribute("data-kind")) === "success");
await page.screenshot({ path: path.join(out, "03-direct-installed.png") });
console.log("saved 03-direct-installed.png");

// Manager watchface path still works.
await frame().locator('[data-action="install"]').filter({ hasText: "重新安装" }).click();
await waitText("#noticeText", "已切换到 Canopus 安装表盘", 6000);
check("manager watchface path still succeeds", (await text("#noticeText")).includes("Run"));
check("progress reached 100% after manager path", (await text("#progressPct")) === "100%", await text("#progressPct"));

// Avatar choose -> preview -> confirm -> done against the Web SDK.
await frame().locator("#tabAvatar").click();
await waitFor(async () => await frame().locator("#panelAvatar").isVisible(), 2000, "avatar tab");
await frame().locator("#avatarChoose").click();
await waitFor(async () => await frame().locator("#avatarConfirm").isVisible(), 4000, "avatar confirm button");
check("avatar preview shown after choose", await frame().locator("#avatarImage").isVisible());
check("avatar pending shows cancel + confirm", (await frame().locator("#avatarCancel").isVisible()) && (await frame().locator("#avatarConfirm").isVisible()));
check("avatar status has KB hint", (await text("#avatarStatus")).includes("已选择图片"), await text("#avatarStatus"));
await page.screenshot({ path: path.join(out, "04-avatar-ready.png") });
console.log("saved 04-avatar-ready.png");
await frame().locator("#avatarConfirm").click();
await waitText("#avatarStatus", "已发送", 5000);
check("avatar upload completes", (await text("#avatarStatus")).includes("查看结果"), await text("#avatarStatus"));
check("avatar choose returns after upload", await frame().locator("#avatarChoose").isVisible());
await frame().locator("#tabInstall").click();
await waitFor(async () => await frame().locator("#panelInstall").isVisible(), 2000, "install tab");

// Mirror settings page: accessible online and offline, validates custom URL, tests mirrors.
await frame().locator("#settingsBtn").click();
await waitFor(async () => await frame().locator("#panelSettings").isVisible(), 2000, "settings panel");
check("settings page opens from header button", await frame().locator("#panelSettings").isVisible());
const settingsNav = await page.evaluate(() => window.__lastNavigation || null);
check("navigation title updates to settings", settingsNav && settingsNav.title === "镜像源设置", JSON.stringify(settingsNav));
check("preset mirror list rendered (9 items)", (await frame().locator("#mirrorPresetsList .mirror-option").count()) === 9);

await frame().locator('[data-mirror-id="jsdelivr-fastly"]').click();
check("dirty badge shown after selecting mirror", await frame().locator("#mirrorDirtyBadge").isVisible());
await frame().locator("#mirrorTestBtn").click();
await waitText("#mirrorNoticeText", "测试完成", 5000);
check("mirror test shows ok badge", (await text('[data-mirror-id="jsdelivr-fastly"] .mirror-result')).includes("ms"));
check("mirror test shows error badge for failing mirror", (await frame().locator('[data-mirror-id="github-raw"] .mirror-result').getAttribute("data-status")) === "err");

await frame().locator("#customMirrorUrl").fill("ftp://bad-mirror.example/");
await frame().locator("#mirrorSaveBtn").click();
await waitText("#mirrorError", "https:// 或 http://");
check("invalid custom mirror shows inline validation error", await frame().locator("#mirrorError").isVisible());

await frame().locator("#customMirrorUrl").fill("https://edgeone.gh-proxy.com");
await waitText("#customMirrorPreview", "https://edgeone.gh-proxy.com/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/");
check("root domain shows auto-expanded preview", await frame().locator("#customMirrorPreview").isVisible());
await frame().locator("#mirrorFallback").uncheck({ force: true });
await frame().locator("#mirrorSaveBtn").click();
await waitText("#mirrorActiveLabel", "自定义镜像源", 3000);
check(
  "root domain auto-expands to full raw mirror url",
  (await text("#mirrorActiveUrl")) === "https://edgeone.gh-proxy.com/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/",
  await text("#mirrorActiveUrl"),
);
check("dirty badge clears after save", !(await frame().locator("#mirrorDirtyBadge").isVisible()));
await page.screenshot({ path: path.join(out, "08-settings-dark.png") });
console.log("saved 08-settings-dark.png");

await frame().locator("#mirrorResetBtn").click();
await waitText("#mirrorActiveLabel", "GitHub Pages", 3000);
check("mirror reset restores default", (await text("#mirrorActiveLabel")) === "GitHub Pages");

await frame().locator("#settingsBackBtn").click();
await waitFor(async () => await frame().locator("#content").isVisible(), 2000, "back to home");
check("back button returns to home", await frame().locator("#content").isVisible());

// Offline state.
await page.evaluate(() => window.__mock.goOffline());
await waitText("#stateTitle", "未连接手环");
check("offline panel becomes visible", await frame().locator("#statePanel").isVisible());
check("content hidden offline", !(await frame().locator("#content").isVisible()));
await frame().locator("#settingsBtn").click();
await waitFor(async () => await frame().locator("#panelSettings").isVisible(), 2000, "settings offline");
check("settings page stays accessible offline", await frame().locator("#panelSettings").isVisible());
await frame().locator("#settingsBackBtn").click();
await waitFor(async () => await frame().locator("#statePanel").isVisible(), 2000, "offline state restored");
await page.screenshot({ path: path.join(out, "05-offline.png") });
console.log("saved 05-offline.png");
await page.evaluate(() => window.__mock.goOnline());
await waitText("#connectionText", "已连接");
await waitFor(async () => (await frame().locator('[data-action="install"]').count()) === 2, 3000, "online options restored");

// Light appearance: a fresh context gives the iframe the light preference from
// its first frame (emulateMedia on the parent did not propagate in this harness).
const lightContext = await browser.newContext({
  viewport: { width: 880, height: 1230 },
  colorScheme: "light",
  deviceScaleFactor: 1,
});
await lightContext.addInitScript(
  ({ session, safe }) => {
    window.__ASTROBOX_WEB_SESSION__ = session;
    window.__ASTROBOX_WEB_SAFE_AREA__ = safe;
    window.__ASTROBOX_WEB_NAVIGATION__ = true;
  },
  { session: "mock-session", safe: { top: 48, right: 0, bottom: 16, left: 0 } },
);
const lightPage = await lightContext.newPage();
await lightPage.goto(`${base}/parent`, { waitUntil: "domcontentloaded" });
await lightPage.waitForFunction(() => window.__mock?.isStateLoaded?.() === true, null, { timeout: 5000 });
const lightFrame = lightPage.frameLocator("#frame");
await waitFor(async () => (await lightFrame.locator("#connectionText").textContent()) === "已连接", 5000, "light connected");
const lightBg = await lightFrame.locator("body").evaluate((el) => getComputedStyle(el).backgroundColor);
check("light appearance actually switches the palette", lightBg === "rgb(242, 242, 247)", lightBg);
await lightPage.screenshot({ path: path.join(out, "06-connected-light.png") });
console.log("saved 06-connected-light.png");
await lightContext.close();

// Narrow viewport.
await page.setViewportSize({ width: 390, height: 844 });
await page.goto(`${base}/parent`, { waitUntil: "domcontentloaded" });
await waitText("#connectionText", "已连接");
const narrowOverflow = await frame().locator("body").evaluate((el) => el.scrollWidth <= window.innerWidth);
check("narrow viewport has no horizontal overflow", narrowOverflow);
await page.screenshot({ path: path.join(out, "07-mobile-dark.png") });
console.log("saved 07-mobile-dark.png");
await frame().locator("#settingsBtn").click();
await waitFor(async () => await frame().locator("#panelSettings").isVisible(), 2000, "mobile settings");
const narrowSettingsOverflow = await frame().locator("body").evaluate((el) => el.scrollWidth <= window.innerWidth);
check("narrow settings viewport has no horizontal overflow", narrowSettingsOverflow);
await page.screenshot({ path: path.join(out, "09-settings-mobile-dark.png") });
console.log("saved 09-settings-mobile-dark.png");

check("no runtime page errors overall", pageErrors.length === 0, pageErrors.join(" | "));
check("no console errors overall", consoleErrors.length === 0, consoleErrors.join(" | "));

await browser.close();
server.close();
const failed = checks.filter((entry) => !entry.ok);
console.log(`\n${checks.length - failed.length}/${checks.length} checks passed`);
if (failed.length) {
  console.error("FAILED:", failed.map((entry) => entry.name).join(", "));
  process.exit(1);
}
