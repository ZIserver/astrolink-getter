# 环聊同步器

按 [AstroBox 插件 API Level 5](https://abox.run/docs/plugin-development/v5) 重写的环聊同步器。
它沿用 v4 的数据源、设备匹配和头像协议，但把界面换成了 Web SDK 页面，并把 AstroLink 的安装方式改成 **`.canopus` 直接进 AstroBox 安装队列**。

> 旧版源码和成品原样保留在 [`../astrolink-getter/`](../astrolink-getter/README.md)。  
> 新版显示名沿用「环聊同步器」，不再带 v5 后缀；目录和包文件名仍带 v5 只用于开发区分。因官方 `AstroBox-NG-Plugin-Repo` 索引暂未保留 `id` 字段，当前清单暂不声明 `id`，以便商店按名称匹配已安装状态。
> 2026-12-31 已同步 v4 `0.1.24` 的改名、DeviceInfo 探针/刷新/DeviceAction 修复，以及 `0.1.28` 的在线索引数据（当前版本 `0.2.9`）。

**当前证据等级：构建级 + 静态级 + 模拟宿主 UI 级，未在 API Level 5 宿主和真机上验证。** 详见下方「验证记录」。

**0.2.9 新增：** 页面左上角品牌 Logo 改为内联插件自身的 `icon.png`，移除手绘 SVG。

**0.2.8 新增：** 新增「镜像源设置」页面（右上角齿轮按钮，在线/离线均可打开），通过 `astrobox:psys-host/storage` 持久化镜像配置；预设扩展至 9 个（新增 `GH-Proxy.org`、`GH-Proxy.com`、`GH-Proxy CDN`、`jsDelivr Quantil`），支持一键测速、失败自动回退开关以及自定义根域名自动补全 `https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/`。

**0.2.7 新增：** DeviceInfo 的 `model`/显示名都识别不了时，用固件版本兜底识别全部已适配机型（如 3.1.35 → 小米手环 9），修复 Mirage 虚拟手环显示“未知设备”。

**0.2.6 新增：** 未知机型 + 已知固件时不再永久停止探测：继续每 3 秒重试 DeviceInfo，并且 `3.100.*` 固件统一兜底识别为 REDMI Watch 6。

**0.2.5 新增：** REDMI Watch 6 的 DeviceInfo SKU `M2523W1` / `M2523W2` 可识别为 RedmiWatch6，并增加 `3.100.031` / `3.100.043` 固件兜底识别；修复 `model == Unknown` 且有固件版本时每秒刷新在线源、一直显示“正在加载在线源…”的问题。

**0.2.4 新增：** 机型识别支持 `REDMI Watch 6`（显示名或 `p65` product），对应索引 `models: ["redmi-watch-6"]` 与 target `redmi-watch-6-3.100.043`。红色手表属于矩形宽屏，因此 Manager 仍走官方入口，AstroLink 模块走 v5 的 Canopus 队列直装。

![v5 连接状态预览（Playwright 模拟宿主）](previews/01-connected-dark.png)

## 改了什么

| 项目 | v4（旧） | v5（本目录） |
|---|---|---|
| 版本 / 名称 | `0.1.24` · 环聊同步器 | `0.2.9` · 环聊同步器 |
| 插件接口 | `psys-world-v4`，导出 `lifecycle` / `event`，UI 回调 `on-ui-render` | `psys-world-v5`，导出 `astrobox:psys-web-v5/backend` 的 `on-load` / `on-event` / `on-web-request` |
| 界面 | Rust `Element` 树 + `ui.render` | 沙箱 iframe 中的单文件 HTML，使用 Web SDK；安装 / 头像两个标签页 |
| 宿主 → UI | 每次 `ui.render` 重绘 | `state.get` 取快照 + `state.changed` 推送（带递增 `revision` 防旧响应覆盖新状态） |
| UI → 宿主 | `on-ui-event` 字符串事件 | `web.request(method, payload)`；长任务先返回快照，实际工作放 `spawn_local` |
| AstroLink 安装 | 按固件下载 `.face`，`mass.send` 写入 `astrolink115` 表盘 id，再切到安装表盘 | 下载 `index.json` 的 `file`（`.canopus`），校验大小/SHA-256，再用 `queue.enqueuePackage` 的 `resType: "canopus"` 入队 |
| 进度 | `astrolink.getter.progress`（MASS） | 管理器表盘仍用前者；模块直装读 `queue.task` 的 `taskId/status/progress/errorCode/errorDetail` |
| 机型/固件匹配 | 主要看 `models`；安装时按 `faces[].firmware` 选表盘 | 额外解析 `targets`，并合并 `faces[].target`，用 `xiaomi-band-9-3.1.35` 这样的精确 target 做预检；读取不到固件就阻止安装 |
| 表盘 id | 硬编码 `canopus_manager` / `astrolink115` | 只有管理器激活表盘还用 `canopus_manager`；不再写 `astrolink115`，也不再切换到 AstroLink 安装表盘 |
| 外观 | 固定深色 | 跟随 `prefers-color-scheme`，支持浅色；四边安全区变量 |
| 头像 | 原始 v4 逻辑 | 协议和 64×64 JPEG 压缩不变；预览、分片进度由网页显示 |

### 仍然必须使用表盘的部分

「不使用表盘」只对 **AstroLink 模块本体**生效：

- `canopus_manager` 是 Canopus 管理器的 **激活表盘**。仍由 `mass.send` 写入 `watchface_id = canopus_manager`，并自动切换过去让用户点 Run。
- Band 9 每次重启后仍要切到该管理器激活表盘点 Run，**不能删除它**。本次没有改这一层。
- 数据源里 `type: "canopus"` 的项不再下载 `faces` 中的 `.face`；只有 `type: "watchface"` 且 id 为 `canopus_manager` 的项走表盘流程。旧数据源无需改字段。

### 直接安装流程

1. `device.getConnectedDeviceList()` 找手环；用显示名先猜机型，`transport.request` 读 DeviceInfo 补全机型/固件。
2. 依次尝试 5 个镜像读 `index.json`，解析 `items[].file / size / sha256 / models / targets`。
3. 用户在 AstroLink 卡片点「直接安装」：
   - 校验当前固件是否在该条目的 `targets`（以及 `faces[].target`）里（读不到固件会先补读一次，仍读不到就停止）；
   - 下载 `item.file`，检查 `size` 和 `sha256`；
   - 调 `host.queue.enqueuePackage({ name, description, deviceAddr, resType: "canopus", source: { tag: "bytes", val: bytes }, watchfaceId: null })`；
   - 等 `queue.task`：`pending → running → waiting_device → succeeded / failed / canceled`；
   - 成功后提示用户到 Canopus 管理器启用模块、重启并重新 Run 激活表盘。
4. 如果管理器表盘还没装：
   - Band 9：自动去装 `canopus_manager` 管理器表盘，装完切表盘并提示 Run（不会自动继续 AstroLink 安装）；
   - 其他机型：打开官方管理器下载页；
   - 管理器表盘的 `targets` 不匹配当前固件时也会拒绝，而不是装错版本。

### 安装状态与按钮

- **表盘列表：支持。** 刷新时调用 `watchface.get_watchface_list`，快照新增 `watchfaces` / `watchfaceLoaded` / `watchfaceError` / `managerInstalled`；页面会显示已安装表盘列表。`canopus_manager` 存在时按钮改为「重新安装」，并标注「已安装 / 当前」。
- **Canopus 模块列表：当前 v5 宿主 API 不支持枚举。** WIT 没有 installed-module-list；`queue` 只能查看本插件提交的任务，`thirdpartyapp` 只能查快应用，`watchface` 只能查表盘。因此模块的 `installed` 仅在本次插件会话里由 `queue.task = succeeded` 确认，之后按钮会改为「重新安装」；重新打开插件后无法从设备重新确认，仍显示「直接安装」。不伪造设备实际状态。
- 管理器未安装时（`watchfaceLoaded && managerInstalled == false`）：Band 9 的模块按钮显示「先装管理器」，其他机型显示「去装管理器」；点击后的既有自动处理流程不变。
- 固件不匹配、正在读取固件、未连接、安装占用等原有禁用按钮逻辑不变。

### v5 IPC 方法

网页调用（`web.request`）：

| 方法 | 参数 | 作用 |
|---|---|---|
| `state.get` | — | 取完整状态快照 |
| `refresh` | — | 启动后台刷新，立即返回 |
| `install` | `{ id }` | 启动安装（自动选择 `.canopus` 队列直装或管理器表盘流程），立即返回 |
| `avatar.choose` | — | 后台打开文件选择，压缩/预览头像 |
| `avatar.confirm` | — | 打开 RingChat `pages/avatar-sync` 并按原协议发分片 |
| `avatar.cancel` | — | 取消待上传预览 |
| `manager.open` | — | 打开官方管理器下载页 |

后端推送 `state.changed`（完整快照 JSON）。后端处理 `timer`、`device-action`、`plugin-message`（MASS 进度 + `queue.task`）和 `interconnect-message`（`ready/ack/cancel`）。所有长任务都在 `spawn_local` 后台跑，Web 请求不会碰宿主 15 秒超时上限。

### 新增/需要的权限

在旧清单基础上新增了 **`queue`**（`host.queue.enqueuePackage` 做 `canopus` 直装必需）；其余沿用：
`device`, `request`, `watchface`, `mass`, `interconnect`, `thirdpartyapp`, `register_interconnect_recv`。

## 目录

```
abox-plugins/astrolink-getter-v5/
├── manifest.json            v5 清单：api_level=5, runtime=component, wasi_version=2
├── Cargo.toml / Cargo.lock  根 crate 是 cdylib 组件；workspace 成员含 core
├── build.rs                 由 wit/ 生成 psys-world-v5 绑定
├── wit/                     API Level 5 WIT（main.wit + deps，已随目录固定）
├── src/lib.rs               v5 组件入口、状态机、设备/安装/头像
├── core/                    纯逻辑 crate（可在本机 cargo test）
│   ├── src/model.rs         schema 2 解析、models/targets 匹配
│   ├── src/avatar.rs        64×64 JPEG、分片消息、ready/ack 解析
│   └── tests/fixtures/index.json   当前在线索引的快照（12-29，AstroLink 0.1.28）
├── web/                     Vite 单文件页面源（index.html / main.js / style.css）
├── vendor/astrobox-plugin-v5/       随目录固定的官方 v5 SDK（AGPL，仅 src + bin）
├── scripts/build.ps1        一键构建 + 核心测试 + 打包 + 验证
├── scripts/verify_abp.py    .abp 结构/清单/自包含 HTML/组件 magic 检查
├── tests/ui/                Playwright 模拟宿主 Web IPC + UI 检查（28 项）
├── previews/                模拟宿主渲染截图（不是真机截图）
├── dist/astrolink-getter-v5-0.2.9.abp   ← 成品
├── plugin.wasm             打包时复制进 .abp 的组件（由 Cargo 产物复制）
└── README.md
```

固定的上游提交：

- WIT：`AstroBox-Plugin-WIT` `571123672aa40ac2e22202872b7f191dd94c6675`（2026-12-24）
- SDK/打包器：`AstroBox-NG-Module-PluginSystem` `232cda1913f71d678fea4e556b818c09f9270c92`（2026-12-24）
- 模板参考：`AstroBox-NG-Plugin-Template-Rust` `c4fb34f1e65dc78f89e917f61a77dafaf88d2e26`

## 构建

要求：Rust（edition 2024，已装 `wasm32-wasip2` target）、Node.js `^20.19 || >=22.12`、Python 3.8+。

```powershell
# 在本目录
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build.ps1
# 产物 dist\astrolink-getter-v5-0.2.9.abp；脚本同时做 core 测试和 ABP 检查
```

脚本内部依次做：

```powershell
npm install --no-audit --no-fund --install-links      # 如 node_modules 不存在
cargo test -p astrolink-getter-core --quiet            # 9 个纯逻辑测试
cargo build --locked --release --target wasm32-wasip2
Copy-Item target\wasm32-wasip2\release\astrolink_getter_v5.wasm plugin.wasm -Force
npm run package                                        # Vite 单文件内联 + astrobox-pack
python scripts\verify_abp.py dist\astrolink-getter-v5-0.2.9.abp
```

`npm run package` 使用固定版本的 Vite + `vite-plugin-singlefile`，把 `web/index.html`、`main.js`、`style.css` 和 SDK 打成包内唯一的 `index.html`，再由 `astrobox-pack` 收集 `manifest.json` / `icon.png` / `plugin.wasm` / `index.html`。`node_modules/`、`target/`、`core/target/` 都是可再生构建产物，不是交付物。

### 验证

```powershell
# 组件校验（如果装了 wasm-tools）
wasm-tools validate plugin.wasm
wasm-tools component wit plugin.wasm

# 模拟宿主 UI：Playwright + 系统 Chrome（默认自动找 Chrome/Edge；可用 CHROME_PATH）
npm run test:ui
# 输出到 tests/ui/shots/，结束时打印 31/31 checks passed
```

本次结果：

- `cargo test -p astrolink-getter-core`：**9/9** 通过（schema 2 fixture、机型识别、精确 target 匹配、JPEG 压缩、分段协议、控制消息解析）。
- `wasm-tools validate plugin.wasm`：通过；`component wit` 确认 world 导入 `astrobox:psys-web-v5/host`、`astrobox:psys-host-v4/queue`、`.../mass`、`.../watchface`、`.../interconnect` 等，导出 `astrobox:psys-web-v5/backend`。
- `scripts/verify_abp.py`：通过；包大小 **358,280 B**，SHA-256 **`a2bc49d5aa6f88724f46d281df2b51a084e3a571e51d8314da38cfb943ed0494`**，`index.html` 36,445 B 且自包含（无外部 script/link）。组件 964,437 B，zip 内 `plugin.wasm`。
- Playwright 模拟宿主（`tests/ui/`，**31/31**）：用真实 Web SDK 握手（`MessageChannel` + session）、真实构建出的 `index.html`、`sandbox="allow-scripts"` iframe，模拟标签页切换、`state.changed`/`queue.task` 风格的进度、MASS 进度、头像 choose/confirm、离线、浅色和 390px 窄屏。**这是模拟宿主的 Web IPC/界面测试，不是 AstroBox 宿主测试。**
- **旧宿主导入尝试（2026-12-26）**：通过本机 AstroBox **2.2.6** 的「添加资源文件」选了这份 `.abp` 三次，均弹出通用的「插件安装失败」提示；`plugins/` 下没有生成新目录，旧版 v4 插件的 manifest 也没变。旧宿主没有给出更细的错误。2.2.6 release 只列到 API Level 4，启动日志里所有插件都是 `wasmtime 48` / `api level 4`，因此这个 v5 包预期会被 `api_level=5` 挡住，等有 API Level 5 的宿主再复测。
- **未完成**：真实 API Level 5 AstroBox 导入/启用/打开；真实 `queue.enqueuePackage(canopus)` 安装；真实手环上的模块启用/重启；真实 BLE 头像传输。本机当时也没有已连接的受支持手环。
- **v4 0.1.28 数据备注**：`index.json` 的 10 Pro `4.103.060` 与 11 `4.100.230` 只写进了 `faces[].target`，顶层 `targets` 仍是旧列表；v5 的预检因此改为取两者的并集，避免把这两个新固件误判为「不匹配」。

### 真机/宿主验证时请重点看

1. 导入 `.abp` 的宿主是否真的支持数字 `api_level: 5`（不支持时会报 `unsupported api_level`）。
2. 连接小米手环 9 / 3.1.35，插件应显示「小米手环 9 / NFC」与「固件 3.1.35」，两张卡片分别是「安装表盘」和「直接安装」。
3. 已有 `canopus_manager` 的情况下点「直接安装」：AstroBox 安装队列应出现类型为 Canopus 的任务；进度来自 `queue.task`，**不应出现 AstroLink 的 `.face` / 表盘切换**。
4. 装完到 Canopus 管理器 → 模块 → 启用；重启手环 → 切回管理器激活表盘点 Run；再打开环聊确认模块工作。
5. 管理器缺失的首次流程：点 AstroLink 应自动进管理器表盘安装并切换；安装 Run 激活后，再点一次「直接安装」。
6. 断开/重连、`waiting_device`、`failed/canceled`、固件不匹配（例如 3.1.32 配 3.1.35 表盘）的提示是否正确。
7. 头像 choose → 预览 → 确认上传 → RingChat 同步页的 `ready/ack` 路径（协议未改，但仍值得回归）。

## 已知风险 / 限制

- **v5 宿主尚未在本机可用**；WIT 有 `queue.enqueue-package` 的 `canopus` 变体（host 源码里也有单测），但真实宿主的队列前端是否能执行 `res_type=canopus` 的插件任务，本次没有跑过。若宿主报错，先看是否宿主构建早于 v5 的 `queue.enqueue-package`。
- 管理器激活表盘仍是 `mass.send` + 自定义 `watchface_id` 的旧路径；没有它无法在 Band 9 上安装/启用模块。**不存在「连管理器表盘都不要」的方案。**
- `.canopus` 用 `source: bytes` 整体放进内存；当前 5 个机型包最大 688,640 B，远小于宿主 1 GiB 的 `MAX_PAYLOAD_BYTES`。如果以后包变大，改成临时文件/`file` source 更省内存。
- 直装成功后 **不会自动启用** 模块，也不会自动重启手环；提示文案要求用户去管理器启用并再 Run。
- 安装队列任务已提交后没有单独的取消按钮；需要取消时可在 AstroBox 队列里取消（若宿主界面允许）。
- `index.json` 仍是远程数据源；`targets` 缺失的旧条目回退到 v4 的「只看 models」行为，`targets` 存在时严格匹配。
- 所有下载是 waki 通过 WASI Preview 2 HTTP 发出；v5 文档说组件运行时可提供，但需要宿主确实实现了 WASI HTTP outgoing（旧 v4 插件已在使用同一能力）。
- `v5` 的页面安全区/浅色来自宿主注入；独立浏览器打开会提示缺少宿主桥接，不会假装可用。

## 预览

都是 Playwright 模拟宿主的渲染结果（非真机截图）：

| | |
|---|---|
| ![连接](previews/01-connected-dark.png) | ![直装中](previews/02-direct-installing.png) |
| 连接状态（深色） | 队列直装进度 33% |
| ![完成](previews/03-direct-installed.png) | ![浅色](previews/06-connected-light.png) |
| 直装完成（没有表盘切换） | 浅色外观 |
| ![头像](previews/04-avatar-ready.png) | ![离线](previews/05-offline.png) |
| 头像标签页 | 离线状态 |
| ![窄屏](previews/07-mobile-dark.png) | |
| 390px 窄屏（无横向溢出） | |
