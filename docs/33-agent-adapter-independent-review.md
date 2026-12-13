> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 33 · Agent 协议独立复核（2026-12-13）

> 由主线汇编独立审查者 9 号的最终结果。审查者只新增 `crates/agker-agents/tests/independent_driver_contract.rs`，没有修改生产实现。全部是本机离线 fixture，不构成真实供应商、CLI 版本矩阵或账号认证验收。

## 冻结实现的独立结果

- `cargo test -p agker-agents --test independent_driver_contract --offline --locked`：12/12。
- `cargo test -p agker-agents --lib --offline --locked`：43/43。
- `cargo clippy -p agker-agents --all-targets --offline --locked -- -D warnings`：退出 0；当时仍有 Cargo manifest 的 unused `agker-agentd` 依赖提示。主线随后确认 agents 源码/测试不再引用该 crate，移除该依赖并由 Cargo 离线刷新 lock；移除后的全 workspace 结果另见本轮集成记录，不将之前结果冒称为无警告。

关键覆盖：
1. 后代持有 stdout 时有界等待 EOF；`Exited` 后不可再写入 session/文本。
2. Codex 未知 frame 内的 `agent_message` 不作为文字或成功证据；未知合法 JSON 不等于完成。
3. stderr 的协议样式内容不建立 native session。
4. native resume 必须精确 ID；ACP load 回放不充当本轮回答；异 session update 被拒。
5. model 请求必须获确认；拒绝和错误 `currentValue` 不回退默认模型。
6. 缺失 stopReason 不推定成功。
7. 成功帧不盖过自然非零退出；ACP end_turn 后 exit 7 的竞态循环 8 次通过。
8. Kimi 只用本轮新增 main-agent wire；历史或 subagent 成功不足，本轮 failed 转为失败。

独立复验源码短哈希：acp `7dfc325d`、turn `27a405a6`、launch `05663c9d`。主线改动不覆盖这些实现。

## 对外能力矩阵

| Agent | 已实现的驱动 | 本轮未证明/未支持 |
|---|---|---|
| Claude | stream-json、精确 native ID 续接、模型参数、第三方 provider 适配 | 真实账号、真实模型、任意 CLI 版本 |
| Codex | exec-json、精确 thread 续接、模型参数、第三方 provider 适配 | app-server 完整双向交互、版本矩阵、真实模型 |
| Gemini | plain 单次、模型参数 | 原生续接、第三方 provider |
| OpenCode/Kimi | 受限 ACP initialize/new/load/resume/model/prompt 及失败关闭，通过 fixture | 安装即能用、宿主登录自动可用、完整 ACP 客户端、在线供应商验收 |

私有 `KIMI_CODE_HOME` / OpenCode XDG 与 DB 路径保护运行作用域，不自动复制宿主凭据。当前没有登录 UI/readiness 闭环；同目录的认证命令见 [29](29-agent-driver-expansion.md)。第三方 route 对新驱动仍拒绝，不能偷偷使用别的账号。

## 不可扩张的保证

- permission UI、客户端文件/终端服务和完整工具闭环未实现；目前拒绝相应请求，不自动批准。
- `TurnHandle.cancel()` 是 crate 受管进程组终止 API；不是可达的聊天取消 RPC，也不保证 ACP 温和 `session/cancel`。
- 网关重启标记 interrupted，不接管原进程。
- ACP 120 秒 timeout 按行重置，不是整次 RPC 总 deadline。
- `TurnResult.code=0` 不足以证明业务成功；网关还检查逻辑错误及正向 result 终态。Gemini plain 为兼容单独检查文本与退出。

Kimi 保守错误判定的参考证据：固定 T3 commit `1b9162fb` 中 `packages/provider-acp-registry/src/server/kimiAcp.test.ts:14-76`。该文件和日志 fixture 不是本轮 Kimi 真机结果。
