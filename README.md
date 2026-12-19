# Canopus 在线获取源 · backend

这个仓库是 **AstroBox 插件 AstroLink Getter 的自建数据源**，提供 Canopus 魔改的模块管理器与环上交流魔改的 AstroLink，不指向官方仓库。

## 端点

- 索引（插件唯一请求入口）：
  `https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/index.json`
- 文件（index.json 里的 `file` 字段）：
  `https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/downloads/<file>`

## 内容

| id | 名称 | 版本 | versionCode | 文件 | 大小 |
|---|---|---|---:|---|---:|
| `canopus_manager` | Canopus 模块管理器 | 0.3.15 | 315 | `downloads/Canopus-Installer-xiaomi-band-9-3.1.35.face` | 313,723 B |
| `canopus_astrolink` | AstroLink（环上交流魔改） | 0.1.15 | 59 | `downloads/astrolink-0.1.15.face` | 167,420 B |

目标：`xiaomi-band-9-3.1.35`。两个包都是 `.face` 表盘式安装包。

## 更新流程

1. 把新的魔改文件放进 `downloads/`
2. 改 `index.json`：version / versionCode / size / sha256
3. `git add . && git commit -m "update" && git push`
4. 插件每次打开都拉 `index.json`，不用重新发版
