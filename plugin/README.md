# 环聊同步器（AstroBox API Level 4）

Apple × Vercel 风格深色 UI，在线读取自建源，下载并通过 `mass.send` 直接安装 Canopus 魔改的模块管理器与环上交流魔改的 AstroLink。

## 数据源

- `https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/index.json`
- 备用：`https://ziserver.github.io/astrolink-getter/index.json`

## 使用

1. AstroBox 连接手环。
2. 打开插件 → 检测到设备后读取 index.json → 显示匹配的安装表盘。
3. 点「安装」→ waki 下载并校验 `.face` → `mass.send` 直接写入，显式传入 `watchface_id`（`canopus_manager` / `astrolink115`），进度由 MASS progress 事件更新。
4. 在插件的「我的头像」点「选择头像」→ 插件裁剪为 64×64 JPEG 并显示预览 → 点「确认上传」才发送。插件用 `thirdpartyapp.launch-qa` 打开 RingChat 的 `pages/avatar-sync` 同步页，页面回报 `ready` 后才通过 `interconnect` 发分片；RingChat 保存到 `internal://files/ringchat/avatars/ringchat-avatar-<id>.jpg`，再通过 AstroLink relay 同步给好友。

权限：`device`、`watchface`、`request`、`mass`、`interconnect`、`thirdpartyapp`、`register_interconnect_recv`。

## 构建

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build.ps1 -Package
# -> dist/plugin.wasm, astrolink-getter-0.1.0.abp
```

依赖：Rust、`wasm32-wasip2` target、waki 0.5.1。
