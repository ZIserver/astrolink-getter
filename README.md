# 环聊同步器（astrolink-getter）

AstroBox 插件 **环聊同步器** 的发布仓库与自建数据源。

- **当前插件（API Level 5）**：[`releases/astrolink-getter-v5-0.2.9.abp`](releases/astrolink-getter-v5-0.2.9.abp)
- **旧版插件（API Level 4 归档）**：[`releases/astrolink-getter-0.1.24.abp`](releases/astrolink-getter-0.1.24.abp)
- **官方插件市场源**：根目录 `index.txt` 指向 `dist/`
- **在线索引（schema 2）**：`https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/index.json`
- **官方 Canopus 管理器**：`https://abox.run/open?source=resv2&id=canopus_manager&provider=OfficialV2`

## 仓库结构

```text
astrolink-getter/
├── index.txt          # AstroBox Plugin-Repo 入口（内容：dist）
├── dist/              # 官方插件市场抓取目录（manifest.json / plugin.wasm / icon.png / index.html）
├── index.json         # schema 2 在线资源索引
├── downloads/         # 当前 index.json 引用的资源文件（23 个，仅保留最新版）
├── releases/          # 历史与当前 .abp 安装包（v4 0.1.0–0.1.24，v5 0.2.1–0.2.9）
├── plugin-v5/         # 当前 API Level 5 插件源码（说明见 plugin-v5/README.md）
└── plugin/            # 旧版 API Level 4 插件源码归档
```

## 内置镜像源（v5 0.2.8）

插件右上角设置按钮可打开「镜像源设置」页面（在线/离线均可使用），通过 `astrobox:psys-host/storage` 持久化，支持一键测速、失败自动回退及自定义根域名自动补全 `https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/`：

- **GitHub Pages**：`https://ziserver.github.io/astrolink-getter/`
- **GH-Proxy.org**：`https://gh-proxy.org/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/`
- **GH-Proxy.com**：`https://gh-proxy.com/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/`
- **GH-Proxy CDN**：`https://cdn.gh-proxy.org/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/`
- **jsDelivr Quantil**：`https://quantil.jsdelivr.net/gh/ZIserver/astrolink-getter@main/`
- **jsDelivr Fastly**：`https://fastly.jsdelivr.net/gh/ZIserver/astrolink-getter@main/`
- **jsDelivr GCore**：`https://gcore.jsdelivr.net/gh/ZIserver/astrolink-getter@main/`
- **GHProxy.net**：`https://ghproxy.net/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/`
- **GitHub Raw**：`https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/`

所有镜像下载的 `.canopus` 与 `.face` 都会校验文件大小和 SHA-256。

## 当前资源（`index.json` schema 2）

- **`canopus_manager`**：仅 `xiaomi-band-9`（手环 9 / NFC），版本 `0.3.15` / `315`，文件 `downloads/Canopus-Installer-xiaomi-band-9-3.1.35.face`（365,004 B），安装时 `watchface_id` 写为 `canopus_manager`。
- **AstroLink（环聊魔改）`0.1.42`**：按机型分 6 个 `.canopus` 包：

| 机型 | 文件 | 大小 | 适配固件（targets） |
| --- | --- | ---: | --- |
| 小米手环 9 / NFC | `downloads/xiaomi-band-9/astrolink-0.1.42.canopus` | 293,888 B | `3.1.32`, `3.1.35` |
| 小米手环 9 Pro | `downloads/xiaomi-band-9-pro/astrolink-0.1.42.canopus` | 147,968 B | `3.1.190` |
| 小米手环 10 | `downloads/xiaomi-band-10/astrolink-0.1.42.canopus` | 276,480 B | `3.1.28`, `3.1.33` |
| 小米手环 10 Pro | `downloads/xiaomi-band-10-pro/astrolink-0.1.42.canopus` | 557,568 B | `3.101.036`, `3.101.043`, `4.103.053*`, `4.103.060*` |
| 小米手环 11 | `downloads/xiaomi-band-11/astrolink-0.1.42.canopus` | 685,568 B | `4.100.139`, `4.100.155`, `4.100.179`, `4.100.211`, `4.100.230` |
| REDMI Watch 6 | `downloads/redmi-watch-6/astrolink-0.1.42.canopus` | 277,504 B | `3.100.031`, `3.100.043`（待真机验证） |

> `*` `4.103.053` / `4.103.060` 已改为 hook `feature_register_all` 全局函数表指针（`0x200d6fa0` / `0x200d7020`），在 JS 线程 `Application::init` 与 `Application::run` 之间同步注册（构建级验证），待真机验证；`4.100.211` 采用上游 `leset0ng/astrolink` 的 ABI，`4.100.230` 为静态恢复 + 构建级验证，待真机验证。

## 插件工作流程（v5）

1. **识别设备与固件**：读取已连接设备列表，通过 `DeviceInfo` 探测机型和固件版本；显示名/型号无法识别时按已知固件版本兜底识别。
2. **检查管理器**：通过 `watchface.get_watchface_list` 检查 `canopus_manager` 表盘是否已安装；手环 9 / NFC 未安装时自动写入 `canopus_manager` 激活表盘并切换提示 Run，其他机型打开官方安装页。
3. **直装模块**：v5 通过 `queue.enqueuePackage(resType: "canopus")` 直接提交 `.canopus` 到 AstroBox 安装队列，不再为 AstroLink 模块本体下载或刷写安装表盘。
4. **头像同步**：选择 PNG / JPEG 裁切为 64×64 后打开 RingChat `pages/avatar-sync`，经 `interconnect` 分片传输（240 B / 片，ACK / 超时重发）同步给好友。

> 说明：因官方 `AstroBox-NG-Plugin-Repo` 索引暂未保留 `manifest.id`，v5 `0.2.7` 起暂移除清单中的 `id` 字段以保证插件市场正常匹配已安装状态；曾安装过带 `id` 旧版的用户需先卸载再安装新版。

## 更新日志

### 环聊同步器（v5）

- **0.2.9**（2027-01-01）：顶部左侧品牌 Logo 改为内联插件自身的 `icon.png`。
- **0.2.8**（2027-01-01）：新增「镜像源设置」页面（持久化、一键测速、失败回退开关、自定义根域名自动补全 raw 路径），预设扩展至 9 个。
- **0.2.7**（2027-01-01）：固件兜底识别覆盖全部已适配机型并在型号未知时重试探测；暂移除 `manifest.id` 以兼容插件市场匹配。
- **0.2.5–0.2.6**（2027-01-01）：支持识别 REDMI Watch 6（`M2523W1` / `M2523W2` 及 `3.100.*` 固件兜底），修复刷新循环。
- **0.2.4**（2027-01-01）：新增 REDMI Watch 6 识别与支持。
- **0.2.3**（2027-01-01）：接入 `watchface.get_watchface_list` 展示表盘列表与安装状态。
- **0.2.1–0.2.2**（2026-12-31）：基于 API Level 5 重写为 Rust component + Web SDK 页面，支持 `.canopus` 队列直装。

### AstroLink（环聊魔改）

- **0.1.42**：修复 REDMI Watch 6 固件 `3.100.031` 的 `LEGACY_EXTENSION_LIST` 偏移错误（`0x3c3cf298` → `0x3c3cf290`，原地址偏了 `+8` 字节，导致扩展链表挂错/`-1105`，快应用识别不到 `__canopusAstrolinkNative`）；其余机型同步版本号。
- **0.1.41**：修复小米手环 10 Pro OS4 `4.103.053` / `4.103.060` 快应用识别不到 `canopus.astrolink` 的问题：原 `AppManagerImpl::launchApp` 返回 `App` 包装对象而非 `Application*`，且返回时 `Application::run()` 已执行完；改为 hook `feature_register_all` 全局函数表指针（`0x200d6fa0` / `0x200d7020`），复制原 27 项表并追加注册回调，在 JS 线程 `Application::init()` 与 `Application::run()` 之间同步注册（待真机验证）。其余机型同步版本号。
- **0.1.40**：全设备改为双档位 BLE 扫描（后台常态低功耗被动扫描 + 去重；「添加好友」`discovery` 页切回高占空比扫描，经 `Stop -> Idle -> Start` 过渡并带 4s 重试退避），大幅降低后台扫描功耗（手环 9/9 Pro 后台改为 `1000ms/50ms` 5% 被动扫描）。
- **0.1.39**：新增 REDMI Watch 6 固件 `3.100.031` 支持，与 `3.100.043` 共用 `redmi-watch-6` 包；其余机型同步版本号。
- **0.1.38**：移除广播对手机链路占用和上传临时文件检测的依赖，修复部分 9 Pro / 10 Pro「附近的人」为空。
- **0.1.37**：仅在「添加好友」的 discovery 广播自动停止后重新开启，避免普通聊天页重复启动广播。
- **0.1.36**：启用 REDMI Watch 6（`3.100.043`）支持（待真机验证）。
- **0.1.35**：未连接邻居过期窗口放宽至 5 秒（RingChat `age≤50`）。
- **0.1.34**：允许较高 ID 在对方广播时回拨；邻居上限 8→16；好友白名单持久化至 KV；relay 运行时不覆盖已保存 node。
- **0.1.33**：修复附近的人搜到几秒后消失/单边搜不到的问题。
- **0.1.29–0.1.32**：手环 10 Pro OS4 `4.103.053` / `4.103.060` 架构重写、静态恢复与诊断日志。
- **0.1.27–0.1.28**：定时器降频（100ms→250ms）降低后台耗电，修复上传检测标志竞态。
- **0.1.25–0.1.26**：手环 11 采用上游 `4.100.211` ABI 并新增 `4.100.230`；10 Pro 补入 `4.103.060`。
- **0.1.18–0.1.24**：连续广播收敛至「添加好友」页；通知图标 48×48 对齐；`poll` 追加 `last-seen age`。

## Canopus 安装器源码（AGPL-3.0-only）

`downloads/Canopus-Installer-xiaomi-band-9-3.1.35.face` 包含修改后的 Canopus Supervisor / Manager，按上游 **AGPL-3.0-only** 发布（Supervisor、Manager、安装器不在模块豁免内）。

- 上游：https://github.com/AstralSightStudios/Canopus
- 源码分支：https://github.com/ZIserver/Canopus/tree/zopus/band9-3.1.35
- 对应提交：`eebd26e04bf440f10c1d8cbe8a3974935880b3e3`
- 修改：Band 9 Manager 概览页名 `Zopus` → `Canopus`；安装表盘标题改为 `Canopus Installer`，并基于该源码重新构建安装表盘（SHA-256 `41ece1f0b58d2e21972e72c7694f80e79a8b623c8e3ade6a250abb3add85cd48`）。
- 许可证：https://github.com/ZIserver/Canopus/blob/zopus/band9-3.1.35/LICENSE
