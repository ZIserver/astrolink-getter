# AstroBox 插件 SDK v5

JavaScript 和 Python 插件只需要 Node.js 打包，不需要 Rust、本机 Python 或本机 QuickJS。插件后端在 AstroBox 内运行。界面可用 Web SDK 与后端通信，也可使用独立的导航模块。

## 官方模板

示例和各自的打包命令位于独立模板仓：

- [Rust 模板](https://github.com/AstralSightStudios/AstroBox-NG-Plugin-Template-Rust) 直接构建 API v5 Wasm 组件。
- [JavaScript 模板](https://github.com/AstralSightStudios/AstroBox-NG-Plugin-Template-JS) 提供内置 QuickJS-ng 和自带 SpiderMonkey 两种示例。
- [Python 模板](https://github.com/AstralSightStudios/AstroBox-NG-Plugin-Template-Python) 提供内置 CPython 和自带 CPython 组件两种示例。

将示例打成 `.abp` 并导入支持 API 5 的 AstroBox，点击 **Send echo** 即可验证回复和 `echo.received` 事件。SDK 本身可在本目录执行 `npm ci` 和 `npm test` 进行测试。

## 打包自己的插件

从本地 SDK 安装（没有发布到 npm）：

```sh
npm install --save-dev --install-links /absolute/path/to/sdk/v5
npx astrobox-pack pack . --web web/index.html --out dist/my-plugin.abp
```

也可在 SDK 执行 `npm ci` 后，直接运行 `node /absolute/path/to/sdk/v5/bin/astrobox-pack.js pack ...`。`pack` 默认从当前目录读取 `manifest.json`，输出 `<name>.abp`；`--out` 相对于命令的当前目录。`--web` 相对于插件项目根目录，它的构建结果会直接写入 ZIP 中的 `web_entry`，不修改源文件。

在现有插件清单字段（`name`、`icon`、`version`、`description`、`author`、`website`、`wasi_version`、`permissions`）基础上设置：

| 字段 | 值 |
| --- | --- |
| `api_level` | `5` |
| `runtime` | `javascript`（QuickJS-ng 0.18.0）、`python`（CPython 3.15.2），或 `component`（Wasm component，省略时为默认） |
| `entry` | 后端文件，例如 `backend/main.mjs`、`backend/main.py` 或 `plugin.wasm` |
| `web_entry` | 可选；ZIP 内单一 UTF-8 `.html` 文件，最大 8 MiB（未压缩） |
| `additional_files` | 可选；后端模块和数据文件的相对路径列表。只收录明确列出的文件，不自动扫描目录或跟踪后端导入 |

脚本后端的 `wasi_version` 用 `0`。ZIP 根目录存放 `manifest.json`，同时保留 `icon` 和 `additional_files` 约定。CLI 把 `web_entry` 加入包内清单的 `additional_files`（已有则不重复），让仍按该字段收集文件的市场工具不会漏掉界面。路径使用 `/` 分隔，不用 `..` 或符号链接。

- **默认 Web 构建**：用 `<script type="module" src="./main.js">` 引入 Web JS，使用 Vite 能处理的 CSS、图片和字体引用。官方配置使用固定版本的 Vite 和 singlefile 插件，不加载项目的 Vite/PostCSS 配置，不复制 `public/`，并拒绝会额外生成资源文件的构建。
- **已有构建产物**：省略 `--web`，CLI 直接收录 `web_entry`。作者需保证 HTML 自包含：内联脚本和 CSS，图片/字体等资源用内联内容或 data URL。界面运行在仅允许脚本的沙箱 iframe 中，CSP 禁止外部资源加载和 `fetch`；不要把 iframe 自身导航当作应用路由。运行时拼接的 URL（包括同包其他文件）不会被自动改写。
- **无界面插件**：清单不填 `web_entry`，也不传 `--web`。

## JavaScript 后端

入口是 ES module，按需提供命名导出：

```js
export function onLoad(host) {}                         // 可省略
export function onEvent(kind, payload, host) {}         // 可省略

export function onWebRequest(method, payload, host) {
  if (method !== "echo") throw new Error(`Unknown method: ${method}`);
  host.emit("echo.received", payload);
  return { echo: payload };
}
```

可返回立即值或 Promise。运行时提供 QuickJS 的 `qjs:std` / `qjs:os`，不是 Node.js：没有 Node 内置模块、npm 模块解析或 DOM。依赖用相对路径导入，并在清单中列出实际使用的模块；也可自行预先打成 ES module。

## Python 后端

入口是 `.py` 文件，按需实现：

```python
def on_load(host):                         # 可省略
    pass


def on_event(kind, payload, host):          # 可省略
    pass


def on_web_request(method, payload, host):
    if method != "echo":
        raise ValueError(f"Unknown method: {method}")
    host.emit("echo.received", payload)
    return {"echo": payload}
```

推荐使用普通 `def`。`async def` 可以组合立即完成的 awaitable，但不会运行 `asyncio` 事件循环：需要挂起的回调会得到明确错误。`host.emit` 和 `host.call` 本身都是同步方法，不要直接 `await` 它们。可从入口目录导入显式打包的纯 Python 模块；不要依赖本机的 `site-packages` 或本机原生扩展。

脚本后端可读取 `/plugin` 下打包的文件，但不能修改安装包或继承宿主环境变量。**`host` 的非 UI 能力直接由 v5 WIT 生成**，并复用组件后端的权限检查。比如 JS 用 `host.device.getConnectedDeviceList()`，Python 用 `host.device.get_connected_device_list()`；脚本可使用 `host.websocket` 和 `host.httpServer` / `host.http_server`。内置解释器使用 WASI Preview 1，不直接提供 WASI 0.3 的原始 Socket。详见 [类型、宿主方法和可选回调](script-host.md)。`host.emit(topic, payload)` 仍只向已就绪的插件界面发事件。

请求、响应及事件内容使用 JSON 可表示的值；异常会变成请求错误。方法名和事件主题限定为 1–96 个 ASCII 字符（字母、数字或 `. _ : -`），Web 消息 JSON 文本最多 256 KiB（UTF-8）。不要依赖界面打开前发出的事件；打开时需要的初始数据由界面主动请求。

## 自带解释器或其它组件后端

将 `runtime` 设为 `component`（默认），`entry` 指向自包含的 `.wasm` 组件。导入与导出契约见 [WIT 的 `psys-world-v5`](../../wit/main.wit)。组件用 `astrobox:psys-web-v5/backend.on-web-request` 接收 Web 请求，用 `astrobox:psys-web-v5/host.emit` 推送事件。设备、安装队列等非 UI 能力仍有组件接口可用；v2–v4 的元素树、渲染事件与旧卡片注册不属于 v5。组件内可以带自己的语言运行时，但包体会更大；使用内置解释器时不需要这个步骤。

### 原始网络：WASI 0.3

需要 TCP / UDP 的 **组件后端** 使用 WIT 的 `psys-world-v5-sockets`，或在自己的 world 中导入 `wasi:sockets/types@0.3.0` 和 `wasi:sockets/ip-name-lookup@0.3.0`。SDK 的 WIT 目录已附上这两个标准接口所需的上游定义。v5 不加载 v4 的 `astrobox:psys-host-v4/socket`，也不开放 Preview 2 的 sockets；Preview 2 的文件、stdio 等非网络接口仍可用。旧的 `tcp-upgrade-tls`、事件推送等不是 WASI Socket API，组件需要自行选择 TLS 和处理流。

| 操作 | 清单与宿主授权 |
| --- | --- |
| TCP 出站 | `socket.tcp` |
| TCP 监听 | `socket.tcp.listen` |
| UDP | `socket.udp` |
| 访问本地／非公网地址或绑定非回环监听 | 额外需要 `socket.lan` |
| DNS | 需 `socket.tcp` 或 `socket.udp`；未经 `socket.lan` 授权会过滤非公网结果 |

内置 JS/Python 不提供原始 TCP/UDP 绑定。它们仍保留 WebSocket 和 HTTP 服务器等由 AstroBox WIT 生成的接口；如果插件依赖原始 Socket，请使用组件后端。

## Web SDK

```js
import { connectAstroboxWeb } from "@astrobox/plugin-v5/web";

const web = connectAstroboxWeb();
const unsubscribe = web.on("echo.received", (payload) => console.log(payload));
try {
  // request 会等待 ready 握手，也可以显式 await web.ready。
  const reply = await web.request("echo", { text: "Hello" });
  console.log(reply);
} catch (error) {
  console.error(error.message);
}
// 不再订阅时：unsubscribe()；桥接不再使用时：web.close()。
```

每个 iframe 页面只创建一个客户端并共享它。`timeoutMs` 可设置握手及每次请求的超时（默认 30 秒）；`close()` 关闭端口、移除监听并拒绝等待中的请求。

### 页面安全区（Safe Area）

宿主会让插件 iframe 铺满整个可用视口（`Header` 悬浮在上方），并将四边安全区（单位 `px`，已综合宿主顶栏悬浮高度与系统安全区）传给插件遵循：

- **CSS 变量（开箱即用）**：宿主会在加载时注入 `--astrobox-safe-area-top`、`--astrobox-safe-area-right`、`--astrobox-safe-area-bottom`、`--astrobox-safe-area-left`；使用 `connectAstroboxWeb()` 时，SDK 会在安全区变化时自动同步更新这些 `:root` 变量。插件背景或全屏画布可铺满视口，交互控件、固定栏与主要内容区应使用这些变量预留边距（例如 `padding-top: var(--astrobox-safe-area-top, 0px)`）。官方 `@astrobox/plugin-v5/navigation.css` 已默认接入。
- **JS API**：通过 `web.getSafeArea()` 读取当前 `{ top, right, bottom, left }`，通过 `web.onSafeAreaChange((insets) => { ... })` 订阅窗口缩放、旋转或安全区变化（返回取消订阅函数）。

握手先由子页面向 `window.parent` 发送 `{ astroboxWeb: 5, session, type: "ready" }`（`session` 取自 `window.__ASTROBOX_WEB_SESSION__`，初始安全区取自 `window.__ASTROBOX_WEB_SAFE_AREA__`）。父窗口返回 `{ astroboxWeb: 5, type: "connect" }` 和一个 `MessagePort`，这条消息不带 session。SDK 校验消息来源确实是父窗口，再在端口上发 `connected`，等待父窗口的 `ready` 确认。此后只走端口，不再通过窗口传输数据；端口消息均带 `{ astroboxWeb: 5, session, type }`。其中宿主向插件推送安全区更新的消息为 `{ astroboxWeb: 5, session, type: "safe-area", insets }`。请求携带字符串 `id`、`method` 和 JSON 字符串 `payload`；响应携带同一 `id`、`ok`，以及 JSON 成功数据或纯文本错误；事件携带 `topic` 和 JSON 字符串 `payload`。

## 插件内导航

使用 `createRouter` 一次性注册命名页面。路由名可用 ASCII 字母、数字、`_` 和 `-`。`title` 默认使用路由名，`tab` 字段将页面注册为标签页，字段值是标签栏文字。各实例拥有独立的内存栈，重新打开插件时从 `initialRoute` 开始。

```js
import { createRouter } from "@astrobox/plugin-v5/navigation";
import { mountNavigation } from "@astrobox/plugin-v5/navigation/dom";
import { connectAstroboxWeb } from "@astrobox/plugin-v5/web";
import "@astrobox/plugin-v5/navigation.css";
import homeIcon from "./home.png";
import homeSelectedIcon from "./home-selected.png";
import settingsIcon from "./settings.png";

const web = connectAstroboxWeb();
const router = createRouter({
  initialRoute: "home",
  routes: {
    home: { title: "首页", tab: "首页" },
    settings: { title: "设置", tab: "设置" },
    detail: { title: "设备详情" },
  },
});

// #plugin 为容器，由插件为它确定高度。
const unmount = mountNavigation(document.querySelector("#plugin"), router, {
  web,
  tabIcons: {
    home: { src: homeIcon, selectedSrc: homeSelectedIcon },
    settings: { src: settingsIcon },
  },
  tabBarAppearance: { iconBackground: false, hoverBackground: false },
  backLabel: "返回",
  tabBarLabel: "插件页面",
  pages: {
    home({ container }) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "ab-v5-nav__button";
      button.dataset.variant = "primary";
      button.textContent = "打开设备详情";
      button.onclick = () => router.navigateTo("detail", { id: "band-1" });
      container.append(button);
    },
    settings({ container }) { container.textContent = "设置"; },
    detail({ container, route }) { container.textContent = route.params.id; },
  },
});
```

| 方法 | 行为 |
| --- | --- |
| `navigateTo(name, params?)` | 将一个新的普通页面压栈。同名页面可以有多个实例。 |
| `redirectTo(name, params?)` | 用一个新的普通页面替换栈顶。替换栈底时，新页面成为栈底。 |
| `navigateBack(delta = 1)` | 弹出指定数量的页面，`delta` 为正整数。最多返回到本地栈底。 |
| `reLaunch(name, params?)` | 清空整个栈，以指定的普通页或标签页作为新栈底。同名也会创建新实例。 |
| `switchTab(name)` | 只接收标签页名。清空详情页。目标若已是当前栈底，就复用该实例。切到其他标签会清理原标签页面，并创建新的栈底。 |

`params` 是可选的字符串键值对象，入栈时复制为只读快照。方法同步执行，状态改变时返回 `true`。已经在栈底时返回、或已经在目标标签首页时切换均返回 `false`。无效参数或未知路由会抛出异常，栈保持原样。用自己的框架渲染时，通过 `router.getSnapshot()` 读取 `current`、`stack` 和 `canGoBack`，通过 `router.subscribe(listener)` 订阅变化，返回值用于取消订阅。

AstroBox 内的 v5 插件共用一条宿主顶栏。把已有的 `web` 客户端传给 `mountNavigation` 后，顶栏显示当前路由标题。详情页的返回键弹出插件栈，右侧胶囊提供插件详情、插件设置（如已启用）和关闭。自绘渲染器可直接调用 `web.bindNavigation(router)`，卸载时调用返回的取消绑定函数。使用旧版 SDK 打包的插件可以升级 SDK 并重打包接入这套顶栏。

在 iOS 上从左边缘侧滑或在 Android 上使用预见式返回时，栈底由 AstroBox 收起整个插件。插件有上一页时，宿主将手势交给当前绑定的路由。使用新版 SDK 的 `mountNavigation` 和配套 CSS 可预览上一页，取消时保持原路由、滚动位置及页面生命周期，确认后只退一层。关闭 `animatePages` 或开启减少动态效果时仍可返回。自绘界面可以传入 `web.bindNavigation(router, progress => { ... })`，用 0 到 1 的进度渲染预览，收到 0 时撤销预览。提交由 SDK 调用 `router.navigateBack()`，回调中无需自行出栈。

默认底栏在标签首页显示图标和文字。`tabIcons` 按路由名传入随包内联的图片，`selectedSrc` 可为选中态提供单独图标。只声明标签文字也可以使用。`tabBarAppearance.iconBackground: false` 关闭选中图标的底色，`tabBarAppearance.hoverBackground: false` 关闭鼠标悬停底色，两项可独立设置。键盘焦点提示仍可见。

独立预览时 DOM 渲染器提供本地顶栏，`headerActions` 在预览顶栏右侧显示，进入 AstroBox 后则放在内容区的操作行。页面按钮加上 `ab-v5-nav__button` 即可使用默认样式，再加 `data-variant="primary"` 可突出主操作。

默认样式根据 WebView 的浅色或深色模式切换。可以在插件容器上设置 `--ab-v5-nav-background`、`--ab-v5-nav-surface`、`--ab-v5-nav-text`、`--ab-v5-nav-muted`、`--ab-v5-nav-accent`、`--ab-v5-nav-accent-text`、`--ab-v5-nav-line`、`--ab-v5-nav-control` 和 `--ab-v5-nav-selected` 调整颜色。`--ab-v5-nav-font`、`--ab-v5-nav-gutter` 和 `--ab-v5-nav-header-side` 分别控制字体、边距和顶栏两侧留给按钮的宽度。插件可以用自己的 CSS 覆盖默认样式，也可以省略 `navigation.css` 并自行定义布局。`--ab-v5-nav-tab-icon-size` 控制底栏图标尺寸。`showHeader: false` 关闭预览顶栏和内容操作行，`showTabBar: false` 关闭底栏。自绘控件可订阅同一个 router，并使用 DOM 渲染器管理页面生命周期。

默认页面动效为 200ms。入栈和返回用方向相反的轻滑淡入淡出，切换标签用交叉淡入淡出。设置 `animatePages: false` 可关闭动效。系统开启减弱动态效果时会自动关闭。快速导航会结算上一段动效，并立即切到最新页面。

页面工厂首次显示对应路由实例时执行，被覆盖的页面保留 DOM。可返回 `{ onShow, onHide, onUnload }` 挂接显示、隐藏和卸载，例如在 `onHide` 暂停轮询。也可直接返回一个函数作为 `onUnload`。生命周期回调在路由变化时执行。离场视图在动效结束前保持不可交互，随后隐藏或移除。调用 `unmount()` 可移除渲染器及其页面。

页面切换发生在当前 iframe 的内容区。插件路由使用独立的内存栈，宿主顶栏的返回键弹出插件内页面，关闭键退出插件。整个 iframe 共用一个 `connectAstroboxWeb()` 客户端，页面切换无需重连。[JavaScript 模板仓](https://github.com/AstralSightStudios/AstroBox-NG-Plugin-Template-JS) 中的 `examples/v5` 用 Echo 和 Navigation 两个标签展示入栈、替换、返回和重开。
