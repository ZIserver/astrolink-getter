import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
import { chromium } from "playwright-core";

const here = path.dirname(fileURLToPath(import.meta.url));
const project = path.resolve(here, "../..");
const abp = process.argv[2] || path.join(project, "dist", "astrolink-getter-v5-0.2.3.abp");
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

// Offline state.
await page.evaluate(() => window.__mock.goOffline());
await waitText("#stateTitle", "未连接手环");
check("offline panel becomes visible", await frame().locator("#statePanel").isVisible());
check("content hidden offline", !(await frame().locator("#content").isVisible()));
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
