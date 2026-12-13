> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 对话驱动扩展：OpenCode / Kimi

## 结论与范围

安装目录不等于对话驱动。原有安装器认识多个 CLI，但 `launch::profile_for_session` 原先只有 Claude / Codex / Gemini 的非交互启动与 stdout 解析；其余产品被明确拒绝，而非安装按钮失效。本轮只改 `crates/agker-agents/src` 及本文，不改安装器、web、store、frontend。

本轮新增 **OpenCode / Node 版 Kimi 的 ACP JSON-RPC 对话适配实现**。这表示有实现，不表示用户当前安装版本、认证、供应商网络或真实模型已验证就绪。未运行真实供应商模型、未读取或复制用户认证、未做全局安装、未访问 NAS。其他 CLI 仍拒绝，不用 PTY/普通 stdout 冒充支持，也不静默回退 Claude 或用户本机账号。

## 本地证据

均读取离线研究源码，不把下载目录作为 Python 模块目录执行。

- Antumi `5f88e6df`：`packages/core/src/agents/{opencode,kimi}/*-adapter.ts` 明确 argv 为 `['acp']`；`agents/acp/acp-driver.ts` 与相邻实现给出 initialize、session/new、load/resume、model/config option、prompt 和 session/update 契约。OpenCode 录制 fixture `agents/opencode/fixtures/opencode-resume.jsonl` 标示 `OpenCode 2.1.1`，含 ACP v1、loadSession 与 sessionCapabilities.resume。
- Orca `402c22c746`：ACP/Kimi 启动实现；`src/main/kimi/kimi-acp-launch-spec.ts` 明确 `KIMI_CODE_NO_AUTO_UPDATE=1`；`src/shared/agent-session/lifecycle/launch/agent-session-setup-commands.ts` 明确 OpenCode `auth login`、Kimi `login`。
- T3code `1b9162fb3`：`packages/provider-acp-registry/src/server/kimiAcp.ts` 及测试说明 **Kimi Code 2.5.3 / 2.6.1** 失败也可能返回 `end_turn`，真实结果在 main agent 的 `wire.jsonl`。

不宣称所有 OpenCode/Kimi 版本兼容。尤其旧 Python Kimi 的 `--acp`、`KIMI_HOME` 与本次 Node Kimi 的 `kimi acp`、`KIMI_CODE_HOME` 不是同一契约。本轮不额外执行 CLI version 探针；运行时握手不兼容即失败，不降级到猜测 argv。

## 对外 API / web 接入契约

- `run_turn(TurnSpec, callback) -> io::Result<TurnHandle>` 为通用入口；保留 `run_claude_turn` 兼容入口，内部仍按 `spec.agent` 选择驱动。`run_turn_with_script` 是离线 fixture 入口。
- `TurnSpec` 继续使用 `agent / command / prompt / cwd / config_dir / resume / model / env / provider`。调用者必须固定 `(scope, conversation, agent, config_dir, cwd)` 与 native ID 的关联；新上下文明确不传 resume，不能找“最近一次”。工作目录对 OpenCode/Kimi 的 native history 有意义，不能随意跨目录复用。
- `capabilities(agent)` 返回 camelCase：`installAdapter / detectionAdapter / conversationAdapter / nativeSessionAdapter / thirdPartyProviderAdapter / protocol`。是**已实现适配器**，不是安装、认证或在线 readiness。
- OpenCode / Kimi：`conversationAdapter=true`、`nativeSessionAdapter=true`、`thirdPartyProviderAdapter=false`、`protocol="acp-jsonrpc"`。nativeSessionAdapter 表示捕获 ID 与条件 continuation 已实现；是否允许恢复仍取决于本次 ACP initialize 的能力广告。未广告 loadSession 或 resume 时，在发送 prompt 前报错。
- Claude / Codex 保持原有实现；Gemini 为 `protocol="gemini-print"`，plain 单轮文本且 **不支持 native resume**，不能将此前端历史拼接误标为 native session。其余 CLI 的 conversationAdapter 仍 false。
- `Session{id}` 是供应商原生 ID；同轮第一个合法权威 ID 固定，相同重复去重，冲突/空白/option-like/control ID 拒绝；resume 不能变更 ID。不要在网关保存未知或失效进程的晚到 ID。
- 标准事件仍为 `Started / Session / Text / ToolUse / Result{is_error} / Stderr / Exited`。网关要把协议逻辑错误与自然非零进程退出都判失败，不能只看 exit=0；`Exited` 后不再向会话写晚帧。
- web 所需接入：以 capability 而非“已安装”开放会话；原生路由可选新增两驱动；兼容/第三方路由只允许 thirdPartyProviderAdapter=true，不得把第三方 key 丢弃后走 native；保留 Gemini legacy gate（protocol 是 gemini-print）；记录并校验上述会话边界。
- 当前没有新增驱动的私有 scope 登录 UI 或认证 ready 状态。UI 不能显示“安装即能聊”或“认证就绪”。需在使用前由用户对目标私有目录完成认证（见下）。

## ACP 有限子集

1. 启动精确 `command acp`，stdin/stdout 为换行 JSON-RPC 2.0。
2. initialize v1，明确不提供 fs.readTextFile/fs.writeTextFile/terminal。非 v1、malformed JSON/envelope、响应 ID 不匹配、缺 result object 都失败。ACP 单帧上限 1 MiB；每次读取等待 120 秒，**不是整轮总 deadline**，持续通知可能延长等待。
3. 无 resume 时 session/new；有 resume 时只在能力允许时 session/load，或广告 sessionCapabilities.resume 时 session/resume。load 历史通知不作为本轮 Text 重播。
4. 模型选择走 session/set_config_option（现代 model category）或 session/set_model（旧契约），收到成功 ACK 才 prompt；现代响应明确回了不同 currentValue 则失败，不继续 prompt。
5. session/prompt 的 text block 携带 prompt 数据，不把多行或 `--` 开头内容当 argv。仅接受匹配当前 session ID 的 agent_message_chunk / tool_call；工具 ID 去重。并不实现 multimodal、工具结果展示、MCP 配置或用户交互授权。
6. prompt 必须明确 stopReason=end_turn 才可能成功，cancelled/refusal/token-limit/缺失 stopReason 都不冒充成功。Kimi 还必须验证本轮新增 wire 记录。
7. session/request_permission 返回 cancelled 后将该 turn 判失败，**不自动授权**；其他 client-service request 返回 -32601 并失败。工具需要权限时需要未来授权 UI 接口，不能用 bypass 标志解决。
8. Kimi 对本轮 prompt 前定位 `${KIMI_CODE_HOME}/sessions/<workspace>/<id>/agents/main/wire.jsonl` 并取 offset，只接受 offset 后的 main turn.ended(reason=completed)。旧成功、子 agent 成功、缺日志、failed、截断、模糊路径都不算本轮成功；最多等待约 2 秒让结束记录落盘。该结果校验适用于证据中 Node Kimi 布局，其他布局失败关闭。
9. cancel 终止本轮创建的进程组，不依赖供应商是否正确处理 session/cancel。ACP 已确认成功后先给进程约 100ms 自然结束；持久进程由 owner 停止才能合成成功 code，已自然 exit 7 则保留 7/失败。stdout/stderr 在 Exited 前 join，进程退出后管道迟迟不 EOF 约 2 秒后失败关闭并清理进程组。

## 存储与认证：不是“宿主已登录即能用”

config_dir 映射：

- Kimi：`KIMI_CODE_HOME=<config_dir>`，并设 `KIMI_CODE_NO_AUTO_UPDATE=1`。
- OpenCode：`XDG_CONFIG_HOME=<config_dir>/config`、`XDG_DATA_HOME=<config_dir>/data`、`XDG_STATE_HOME=<config_dir>/state`、`XDG_CACHE_HOME=<config_dir>/cache`、`OPENCODE_CONFIG_DIR=<config_dir>/config/opencode`、`OPENCODE_DB=<config_dir>/opencode.db`，并设 `OPENCODE_DISABLE_AUTOUPDATE=1`。

不自动复制宿主 auth/config，不读取登录状态判 ready。进程默认仍继承父环境；私有目录不是“完全隔离环境/秘密沙箱”，显式 env 可以覆盖映射，调用者应只传审核后的路由 env。

以下仅是**用户主动执行**的私有目录认证模板，本轮未执行。需要把两项绝对路径改为实际 staged CLI 可执行文件与该 conversation 的 **同一个** TurnSpec.config_dir；不要用另一个目录登录后期待这里就绪。认证会联系供应商并在该私有目录写凭据，由用户确认选择账号/供应商。

```bash
# Node Kimi，Orca 源码证实 login 为 device-code 流程。
KIMI_BIN='/absolute/path/to/staged/kimi'
SCOPE_DIR='/absolute/path/to/exact-conversation-config-dir'
KIMI_CODE_HOME="$SCOPE_DIR" KIMI_CODE_NO_AUTO_UPDATE=1 "$KIMI_BIN" login

# OpenCode，全部目录须与 turn 一致。
OPENCODE_BIN='/absolute/path/to/staged/opencode'
SCOPE_DIR='/absolute/path/to/exact-conversation-config-dir'
XDG_CONFIG_HOME="$SCOPE_DIR/config" \
XDG_DATA_HOME="$SCOPE_DIR/data" \
XDG_STATE_HOME="$SCOPE_DIR/state" \
XDG_CACHE_HOME="$SCOPE_DIR/cache" \
OPENCODE_CONFIG_DIR="$SCOPE_DIR/config/opencode" \
OPENCODE_DB="$SCOPE_DIR/opencode.db" \
OPENCODE_DISABLE_AUTOUPDATE=1 "$OPENCODE_BIN" auth login
```

预期由供应商 CLI 提示登录流程并写入对应私有状态；具体输出、认证成功与可用模型 **未现场验证**。现有 UI 尚无把用户导向这些私有路径的登录动作；若 CLI 缺少此已核实命令或 ACP 能力，应停下报版本不兼容，不换成宿主用户认证。后续要补私有scope登录 UI 和显式 ready/error 状态，才能形成“安装 → 登录 → 对话”的完整可用闭环。

## 离线验证

只运行 crate 定向 Rust/纯 fixture，不运行 workspace。各命令按任务指定工具链：

```bash
PATH=${RUST_TOOLCHAIN_BIN}:$PATH \
CARGO_HOME=${CARGO_HOME} \
cargo test --manifest-path .//Cargo.toml -p agker-agents --lib

PATH=${RUST_TOOLCHAIN_BIN}:$PATH \
CARGO_HOME=${CARGO_HOME} \
cargo clippy --manifest-path .//Cargo.toml -p agker-agents --lib -- -D warnings
```

本轮 43/43 lib tests 通过，clippy --lib -D warnings 通过，owned Rust 文件已 rustfmt。新增 fixture 用 `/usr/bin/python3 -I` 标准库，不加载真实 CLI/认证/模型；覆盖新建/原生恢复、双 scope、模型 ACK、错误模型拒绝、session/text/tool/result、Kimi rate-limit failed、stale-main + 新subagent 成功不能冒充本轮结束、cancel 与 Exited 最后。原三驱动与跨会话 ID 测试保留。另有独立验收文件由审查者维护，不由本作者修改；其最终结果另行同步。

未承诺：真实供应商端到端成功、账号/权限 UI、所有版本兼容、任意第三方 endpoint/model 路由、多模态、PTY 适配、总执行 deadline、重试/自动恢复、任意 CLI 的 native resume。
