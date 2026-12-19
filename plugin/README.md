# AstroLink 获取器（AstroBox API Level 4 插件）

V5 卡片版 UI（透明底），在线读取 Canopus 自建源，下载并安装 Canopus 魔改的模块管理器与环上交流魔改的 AstroLink。

## 数据源

- `https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/index.json`
- 备用：`https://ziserver.github.io/astrolink-getter/index.json`

## 使用

1. AstroBox 连接手环。
2. 打开插件 → on_load 拉 index.json → 显示两项资源。
3. 点「获取」→ waki 下载 `.face` → `queue.enqueue-install`（watchface）→ 队列里查看进度。

权限：`device`、`queue`。

## 构建

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build.ps1 -Package
# -> dist/plugin.wasm, astrolink-getter-0.1.0.abp
```

依赖：Rust、`wasm32-wasip2` target、waki 0.5.1。
