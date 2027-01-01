# 环聊同步器 · 数据源

AstroBox 插件 **环聊同步器** 的自建数据源。

- 索引：`https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/index.json`
- 文件：`https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/<file>`
- 官方 Canopus 管理器：`https://abox.run/open?source=resv2&id=canopus_manager&provider=OfficialV2`

## API Level 5 重构版

- 源码：`plugin-v5/`，说明见 [plugin-v5/README.md](plugin-v5/README.md)
- 成品：`astrolink-getter-v5-0.2.4.abp`（需要支持 API Level 5 的 AstroBox）
- 通过 `queue.enqueuePackage(resType: "canopus")` 直接安装 AstroLink 的 `.canopus`，不再下载它的安装表盘；`canopus_manager` 激活表盘仍需保留。

## index.json schema 2

每个 item 的 `models` 是适用机型（`xiaomi-band-9` / `xiaomi-band-9-pro` / `xiaomi-band-10` / `xiaomi-band-10-pro` / `xiaomi-band-11` / `redmi-watch-6`）。
插件按连接设备的 name 自动识别机型、只显示匹配的 AstroLink 版本。

- `canopus_manager`：**仅 `xiaomi-band-9`（9 / NFC）**。0.3.15 / 315，
  `downloads/Canopus-Installer-xiaomi-band-9-3.1.35.face`，365,004 B，安装时 watchface id 写为 `canopus_manager`。
- AstroLink（环上交流魔改）：按机型分 6 个 `.canopus` 包：

> 0.1.39：新增 REDMI Watch 6 固件 3.100.031 支持，与 3.100.043 同时打包在 redmi-watch-6 的单个 `.canopus` / `.face` 中；其余机型同步版本号。0.1.38 的广播抑制修复保留。031 目标由官方 target pack 移植，仍待真机验证。
>
> 0.1.38：修复了部分 9 Pro / 10 Pro 上「附近的人」一直为空、请求已发出却收不到的问题：移除广播对手机链路占用和上传临时文件检测的依赖，现在只要在「添加好友」页或处于按需流量窗口就会尝试广播；手机蓝牙断开后仍被误报为连接、或旧 `.upload` 残留时不再永久压制广播。未在真机回归。
>
> 0.1.37：修复 0.1.33 引入的聊天页重启风险：广播自动停止后的重新开启现在只对「添加好友」的 discovery 广播生效，不再在普通聊天页有活跃连接时每个 tick 重复启动广播；适用于反馈中的 4.100.179 / 3.1.33。未真机验证。
>
> 0.1.36：启用了 REDMI Watch 6（3.100.043）的 AstroLink 支持并开始分发。P65 的目标生命周期、扫描和广播已通过模拟器探针；双向 CoC／中继还没有真机确认，属于待真机验证的适配版。
>
> 0.1.35：未连接邻居的过期窗口从 3 秒放宽到 5 秒（RingChat 同步改为 age≤50），降低 25% 扫描占空比偶发漏收广告的闪退风险；连接中邻居仍持续保活。
>
> 0.1.34：继续修连接相关顽固问题：只有对方在广播时较高 ID 也能回拨（修复低 ID 发送方断链后永远连不上）；邻居上限 8→16；好友白名单持久化到模块 KV（重启后不再有认证空窗）；relay 已运行时不覆盖保存的 node。
>
> 0.1.33：修复附近的人“搜到几秒后消失/单边搜不到”：连接建立后底层自动停止可连接广播时，relay 根据 runtime 真实状态重新开启 discovery 广播；有有效 BLE 连接时刷新邻居存活时间。
>
> 0.1.32：0.1.31 的 OS4 AppManagerImpl hook 诊断日志改为同时追加写入设备上的 `/data/log/astrolink/astrolink.log`（并创建目录），`astrolink-os4:` 前缀，方便真机测试拉取。
>
> 0.1.31：为手环 10 Pro 4.103.053 / 4.103.060 的 OS4 AppManagerImpl hook 增加诊断日志（install/launch 时的 manager、vtable、runtime、manager、registry 与 feature_register 返回码），用于真机定位 Feature 注册时机/偏移。
>
> 0.1.30：按 OS4 实际 AppManagerImpl 架构重写手环 10 Pro 4.103.053 / 4.103.060 的 QJS framework hook（旧 ferry::Framework 已移除）；48/48 callable 与 7/7 global 静态确认并重新构建。未真机验证。
>
> 0.1.29：手环 10 Pro 的 4.103.053 / 4.103.060 候选 target 用完整 3.101.043 corpus + OS4 语义复核重做：约 39/48 个 callable 绑定改为 STATIC_RECOVERED，`bt_l2cap_owner` 重新确认为 0x2014F524，其余仍标 CANDIDATE/候选试编译；未真机验证，不要直接用于真机。
>
> 0.1.28：修复刚结束广播窗口就再次收发时 upload 检测标志未复位、可能跳过最多 1 秒上传保护的问题（不影响扫描）。
>
> 0.1.27：降低后台耗电——模块定时器由 100ms 降到 250ms（4Hz），各协议超时按实际时间重新换算；空闲不再遍历上传目录，手机链路状态改为每秒采样一次。保留 BLE 常驻扫描，后台即时收消息不变。
>
> 0.1.26：小米手环 10 Pro 补入 4.103.060（2026-12-21 发布的 p67cn 4.103.060）强制候选试编译；与 4.103.053 一样尚未完成符号恢复，**不要直接用于真机**。
>
> 0.1.25：小米手环 11 换用上游 `leset0ng/astrolink` `2fa87d1` 的 4.100.211 ABI（.211 libuv/async 偏移已复核；上游记录真机验证通过），并新增 4.100.230（Canopus 4.100.230 符号包 + .211 家族布局，静态恢复、构建级验证）；10 Pro 的 4.103.053 仍是候选试编译。
>
> 0.1.24：`poll` 的邻居行追加 last-seen age（100ms ticks）；RingChat 可据此过滤过期邻居，避免实际已停播的最后一位一直留在“附近的人”列表。
>
> 0.1.23：通知图标改为 48×48 对齐画布、中间 40×40 可见图案（留4px透明边，解决40px RGB565行未对齐导致只显示左上角）；仍按固件实际解码格式编码：手环9 用 LVGL v8 RGB565+A，9 Pro 用 v8 ARGB8888，手环10/10 Pro/11 用 v9 ARGB8888。
>
> 0.1.18：连续广播只由「添加好友」页面开启，离开或后台立即关闭。其它普通 RingChat 页面不再保持可发现；模块把通知抑制用的前台状态与广播开关分开。收发消息仍会开 5 秒按需广播窗口，空闲自动关闭；收到消息仍只回一个链路 ACK（当前聊天才另发已读回执）。

| 机型 | 文件 | 大小 | targets |
|---|---|---:|---|
| 小米手环 9 / NFC | `downloads/xiaomi-band-9/astrolink-0.1.39.canopus` | 291,840 B | 3.1.32, 3.1.35 |
| 小米手环 9 Pro | `downloads/xiaomi-band-9-pro/astrolink-0.1.39.canopus` | 146,944 B | 3.1.190 |
| 小米手环 10 | `downloads/xiaomi-band-10/astrolink-0.1.39.canopus` | 274,432 B | 3.1.28, 3.1.33 |
| 小米手环 10 Pro | `downloads/xiaomi-band-10-pro/astrolink-0.1.39.canopus` | 551,936 B | 3.101.036, 3.101.043, 4.103.053*, 4.103.060* |
| 小米手环 11 | `downloads/xiaomi-band-11/astrolink-0.1.39.canopus` | 680,448 B | 4.100.139, 4.100.155, 4.100.179, 4.100.211, 4.100.230 |
| REDMI Watch 6 | `downloads/redmi-watch-6/astrolink-0.1.39.canopus` | 275,456 B | 3.100.031, 3.100.043（待真机验证） |

`*` 4.103.053 / 4.103.060 已按 OS4 新 AppManagerImpl 架构重写 QJS framework hook（48 callable + 7 global 静态恢复，构建级验证）；未真机验证。4.100.211 已换用上游 leset0ng/astrolink 的 ABI；4.100.230 为静态恢复 + 构建级验证，未真机验证。

REDMI Watch 6 启用说明：v5 插件 0.2.4 起能识别 `REDMI Watch 6` / `p65`，只显示 `models: ["redmi-watch-6"]` 的条目。REDMI Watch 6 不走 Band 9 的魔改管理器表盘自动安装，管理器请按插件提示走官方入口；AstroLink 本体走 `queue.enqueuePackage` 直装。

## 插件流程

- 点击 AstroLink：先用 `watchface.get_watchface_list` 查 `id == "canopus_manager"` 的已安装表盘。
- 没装、非 9 系列（9 Pro 不算 9 系列）→ 打开官方获取链接。
- 没装、是 9 / NFC → 自动下载魔改 `Canopus 模块管理器`，直接通过 `mass.send` 写入（watchface_id = `canopus_manager`），再退出本次下载。
- 已装 → 下载匹配该机型的 AstroLink 包，同样通过 `mass.send` 直接写入（watchface_id = `astrolink115`），不进入安装队列。
- 头像上传：在插件「我的头像」选择 PNG / JPEG → 预览并点击「确认上传」→ 插件用 `thirdpartyapp.launch-qa` 自动打开 RingChat 的 `pages/avatar-sync` 同步页 → 页面发 `ready` → 插件才用 `interconnect.send-qaic-message` 发送 64×64 JPEG 分片 → RingChat 保存并刷新资料头像，再通过 AstroLink relay 以 240 字节分片、逐片 ACK/超时重发同步给好友。

## Release

- `v2026.12.20`：插件 `astrolink-getter-0.1.3.abp` + 5 个机型包 + all 包。
- `v2026.12.27`：AstroLink 0.1.25 / 69（手环 11 新增 4.100.211 上游 ABI、4.100.230）与 0.1.26 / 70（手环 10 Pro 补入 4.103.060 候选试编译）。
- `2027-01-01`：AstroLink 0.1.32 / 76（10 Pro OS4 hook 日志写入 `/data/log/astrolink/astrolink.log`）。
- `2027-01-01`：AstroLink 0.1.31 / 75（10 Pro OS4 hook 诊断日志）。
- `2027-01-01`：AstroLink 0.1.30 / 74（10 Pro 4.103.053 / 4.103.060：按 OS4 AppManagerImpl 重构 QJS hook，48 callable + 7 global 静态恢复）。
- `2026-12-31`：AstroLink 0.1.29 / 73（10 Pro 4.103.053 / 4.103.060 候选 target 重做，部分绑定 STATIC_RECOVERED）。
- `2026-12-31`：插件 v5 重构版 `astrolink-getter-v5-0.2.4.abp`（API Level 5、`.canopus` 队列直装）。

## Canopus 安装器源码（AGPL-3.0-only）

`downloads/Canopus-Installer-xiaomi-band-9-3.1.35.face` 包含修改后的 Canopus
Supervisor / Manager，按上游的 AGPL-3.0-only 发布（Supervisor、Manager、安装器不在模块豁免内）。

- 上游：https://github.com/AstralSightStudios/Canopus
- 源码分支：https://github.com/ZIserver/Canopus/tree/zopus/band9-3.1.35
- 对应提交：`eebd26e04bf440f10c1d8cbe8a3974935880b3e3`
- 修改：Band 9 Manager 概览页名 `Zopus` → `Canopus`；安装表盘标题改为 `Canopus Installer`，
  并基于该源码重新构建安装表盘（SHA-256 `41ece1f0b58d2e21972e72c7694f80e79a8b623c8e3ade6a250abb3add85cd48`）。
- 许可证：https://github.com/ZIserver/Canopus/blob/zopus/band9-3.1.35/LICENSE
- 2026-12-29：AstroLink 0.1.27 / 71 后台耗电优化（保留常驻扫描）。
- 2026-12-29：AstroLink 0.1.27 / 71 后台耗电优化；0.1.28 / 72 补一处广播窗口重新开启时的上传检测竞态修复。
