> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# Agker · Rust 架构

## 进程模型（去掉 Electron）

单个二进制 `agker`，三个子命令：

- `agker serve` —— Web 网关 + RPC + 静态前端（axum）。绑定 `0.0.0.0:4780`（可配），只信任局域网/飞牛子域。
- `agker agentd` —— Agent 进程与 PTY 的唯一所有者（tokio + portable-pty），通过 Unix socket 与 core 通信。
- `agker mcp` —— 给 Agent 的 MCP 服务（stdio），由 agentd 拉起。

前端继续用现有 React 渲染层（`packages/desktop/src/renderer`）构建成静态文件，`agker serve` 托管；后续可换前端，不必与后端同批。

## 工作区（crates）

| crate | 职责 |
| --- | --- |
| `agker-protocol` | RPC 方法/事件/数据结构的 serde 定义（单一事实来源） |
| `agker-store` | SQLite（sqlx）+ 迁移；conversations/messages/tasks/stages/settings/providers/credentials/agent_profiles |
| `agker-core` | 领域服务：会话、任务、团队、审批、Agent 检测与安装、provider 注入、MCP、Git |
| `agker-agentd` | Agent 进程/PTY 管理、输出缓冲、健康检查 |
| `agker-web` | axum：静态资源（预压缩、ETag）、`/rpc` WebSocket、`/session`、`/health`、`/preview`、`/visualization` |
| `agker-cli` | 运维子命令：doctor、migrate、provider、agent |
| `agker-fpk` | 飞牛打包脚本与生命周期（复用现有 bash 骨架，改名为 agker） |

## 并发与状态

- tokio 多线程；每个会话一个 actor（mpsc 收命令，broadcast 发事件），避免共享可变状态。
- Agent 输出走 daemon 的 ring buffer + 事件流；断线重连按 `since` 游标补发。
- 数据库写入全部异步、批量；不在请求线程做重活（与现有 core 的设计原则一致）。

## RPC 兼容策略

- JSON-RPC 2.0 over WebSocket，**方法名沿用现有**（`conversations.*`、`tasks.*`、`system.*`…），前端可零改动接入。
- `AGKER_PROTOCOL_VERSION` 独立计数；不兼容变更升版本，前端按版本提示。
- 所有事件带 `seq`，支持 `resume(since)`。

## 安全

- core 只绑 127.0.0.1；网关对外，`/session` 按 Host 白名单下发 token（沿用 `trusted-host` 规则）。
- 设备授权：复用现有 bridge 配对思路（一次性码 + Ed25519 设备密钥 + 可吊销），作为 `agker-auth` 模块。
- 所有文件读写限制在数据目录与项目目录；`/preview` 必须经授权令牌。

## 打包

- `agker` 静态二进制（musl 可选）+ 前端 dist + MCP/插件产物，打 fnOS fpk；无 Node 依赖（Node 只在“一键安装 npm 类 Agent”时用到：打包一个私有 Node/npm 到 `/server/node`，或按需下载）。
- 数据目录 `/vol1/@appdata/agker`，首次启动执行 Antumi→Agker 迁移（见 01）。
