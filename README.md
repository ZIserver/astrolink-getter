# Canopus 在线获取源 · backend

AstroBox 插件 **Canopus(魔改版)** 的自建数据源。

- 索引：`https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/index.json`
- 文件：`https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/<file>`
- 官方 Canopus 管理器：`https://abox.run/open?source=resv2&id=canopus_manager&provider=OfficialV2`

## index.json schema 2

每个 item 的 `models` 是适用机型（`xiaomi-band-9` / `xiaomi-band-9-pro` / `xiaomi-band-10` / `xiaomi-band-10-pro` / `xiaomi-band-11`）。
插件按连接设备的 name 自动识别机型、只显示匹配的 AstroLink 版本。

- `canopus_manager`：**仅 `xiaomi-band-9`（9 / NFC）**。0.3.15 / 315，
  `downloads/Canopus-Installer-xiaomi-band-9-3.1.35.face`，313,723 B，安装时 watchface id 写为 `canopus_manager`。
- AstroLink（环上交流魔改）：按机型分 5 个 `.canopus` 包：

> 0.1.16 起中继改为按需广播：只有发送、转发或回 ACK 时短时广播 5 秒，空闲不广播；扫描仍开启用于接收其他节点的按需广播。

| 机型 | 文件 | 大小 | targets |
|---|---|---:|---|
| 小米手环 9 / NFC | `downloads/xiaomi-band-9/astrolink-0.1.16.canopus` | 288,768 B | 3.1.32, 3.1.35 |
| 小米手环 9 Pro | `downloads/xiaomi-band-9-pro/astrolink-0.1.16.canopus` | 145,408 B | 3.1.190 |
| 小米手环 10 | `downloads/xiaomi-band-10/astrolink-0.1.16.canopus` | 271,360 B | 3.1.28, 3.1.33 |
| 小米手环 10 Pro | `downloads/xiaomi-band-10-pro/astrolink-0.1.16.canopus` | 407,040 B | 3.101.036, 3.101.043, 4.103.053* |
| 小米手环 11 | `downloads/xiaomi-band-11/astrolink-0.1.16.canopus` | 539,648 B | 4.100.139, 4.100.155, 4.100.179, 4.100.211* |

`*` 4.103.053 / 4.100.211 为强制候选试编译，未真机验证。

## 插件流程

- 点击 AstroLink：先用 `watchface.get_watchface_list` 查 `id == "canopus_manager"` 的已安装表盘。
- 没装、非 9 系列（9 Pro 不算 9 系列）→ 打开官方获取链接。
- 没装、是 9 / NFC → 自动下载魔改 `Canopus 模块管理器` 并入队（watchface_id = `canopus_manager`），再退出本次下载。
- 已装 → 下载匹配该机型的 AstroLink 包。

## Release

- `v2026.12.20`：插件 `astrolink-getter-0.1.3.abp` + 5 个机型包 + all 包。
