> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# Agker 重命名与数据迁移

## 命名对照

| 旧 | 新 |
| --- | --- |
| 产品名 Antumi | **Agker** |
| 可执行文件 `antumi` | `agker`（子命令 `serve` / `agentd` / `mcp`） |
| npm 包前缀 `@antumi/*` | `@agker/*`（Rust 侧 crate 前缀 `agker-`） |
| 环境变量 `ANTUMI_*` | `AGKER_*`（保留读取旧变量 6 个月，读到即告警一次） |
| 数据目录 `~/.antumi` | `~/.agker` |
| 飞牛 fpk `appname=antumi`、`/vol1/@appdata/antumi` | `appname=agker`、`/vol1/@appdata/agker` |
| 协议标识 `antumi`（MCP server 名、provider 前缀 `antumi-*`） | `agker` |
| 支持/反馈链接（GitHub zcc050/antumi 等） | Agker 仓库 issue / 站内反馈；**任何界面不得再出现 Antumi** |

## 迁移（首次启动自动执行，幂等）

1. 若 `~/.agker` 不存在且 `~/.antumi` 存在：复制（不移动）`antumi.db`、`sessions/`、`npm-global/`、`model-providers.json`、`credentials.json`、`chat-settings.json`、`projects` 配置到 `~/.agker`。
2. 文本类文件里把绝对路径 `/.antumi` 改写为 `/.agker`，并把 `"antumi-` 前缀的 provider id 改写为 `"agker-`。
3. 生成迁移报告 `~/.agker/migration-report.json`（复制了什么、跳过什么、失败项），界面首次启动展示一次。
4. 旧目录保留不动；`agker doctor` 可再次执行或回滚（删除 `~/.agker` 重来）。
5. 飞牛 fpk：`install_callback` 检测 `/vol1/@appdata/antumi`，存在则做同样的复制到 `/vol1/@appdata/agker`，并记录报告的绝对路径。

## 必须一起改掉的"Antumi 痕迹"

- 界面文案（现 267 条含 Antumi）：窗口标题、About、帮助、错误提示、MCP server 名、agent 提示词里的自我介绍。
- 支持与反馈：不再跳 antumi 的 GitHub / 文档站，改为 Agker 的仓库与站内反馈表单。
- 打包元数据：fpk `display_name`、图标、`maintainer_url`、`distributor`、wizard 文案。
- HTTP `User-Agent`、日志前缀 `[antumi-core]` 等改为 `agker-*`。
- 文档与 README；历史 CHANGELOG 保留但要标注"前身"。
