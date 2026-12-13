> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# Agent 与模型接入专项核查

## 判定口径

- **安装可用**：真实 npm 完成安装，私有前缀内存在可执行文件；假 npm 单测不算。
- **检测可用**：真实二进制 `--version` 正常返回；文件存在不等于检测通过。
- **对话可用**：真实 CLI 在 NAS 发出一轮并返回可读结果；脚本打印固定 JSON 不算。
- **第三方模型可用**：真实 CLI 的请求确实到达选中的供应商，并完成工具调用回合；仅设置环境变量不算。
- 本文“已实现适配”只说明代码路径存在，**不代表上述真机验收通过**。

## 当前代码能力矩阵

所有十项都有安装目录与版本探测适配；本轮未重新执行真包安装，安装/探测真机结果均待验。认证状态探测与原生登录流程尚未移植，不得以“installed”展示“已登录”。

| Agent | 单次对话适配 | 第三方供应商适配 | 原版协议/当前缺口 | 本轮真机结果 |
|---|---|---|---|---|
| Claude Code | 已实现 stream-json | 已实现 Anthropic 环境注入 | 工具审批、恢复、账号仍缺 | 未执行 |
| Codex | 已实现 exec --json | 已实现 Responses 自定义 provider | 配置覆盖仅 argv，密钥仅 env；完整工具流待验 | 未执行 |
| Gemini | 已实现 -p 文本 | 未实现（主动拒绝，不退回原生凭据） | 原生认证流程待移植 | 未执行 |
| OpenCode | 未实现 | 未实现 | 原版 ACP driver | 未执行 |
| Kimi | 未实现 | 未实现 | 原版 `kimi acp` | 未执行 |
| CodeBuddy | 未实现 | 未实现 | 原版 `codebuddy --acp` | 未执行 |
| Pi | 未实现 | 未实现 | 原版 `--mode rpc`，不是 ACP | 未执行 |
| DSH | 未实现 | 未实现 | 原版专用 profile + runtime/provider config | 未执行 |
| MCode | 未实现 | 未实现 | 原版 `mcode acp`，不是猜测的 exec | 未执行 |
| ZCode | 未实现 | 未实现 | 原版 app-server driver，非猜测的 --prompt | 未执行 |

`agker_agents::capabilities(id)` 返回 `installAdapter / detectionAdapter / conversationAdapter / thirdPartyProviderAdapter / protocol`，它们是**代码能力**，不能当作机器就绪状态。前端选择器须同时考虑版本探测、认证与供应商协议。

## 本轮修复

1. Codex 不再收到无效的 Anthropic 专属变量；使用 `-c model_provider="agker"` 与 `model_providers.agker`，`wire_api="responses"`，密钥通过 `AGKER_PROVIDER_API_KEY` 引用，绝不放 argv。子 shell 的同名密钥设为空。
2. Claude 的供应商根地址剥离末尾 `/v1`，避免 SDK 再追加版本形成 `/v1/v1/messages`。
3. 原生 Anthropic Messages、OpenAI Responses 上游新增同线透传，保持 SSE、工具结构；代理上游凭据替换本地凭据。
4. Chat SSE → Anthropic SSE 保留分片 `tool_calls` 的 id/name/arguments。
5. Responses 包装保留上游失败 HTTP 状态，不把 401 包装成成功。
6. `/__token` 轮换要求当前 token，防止已配置鉴权被匿名替换。
7. 撤除无来源的 DSH headless、MCode exec、ZCode --prompt 命令；未移植的协议明确拒绝。

## 协议限制（未完成，不掩盖）

| CLI 侧 / 上游 | OpenAI Chat | Anthropic | OpenAI Responses |
|---|---|---|---|
| Chat | 原样转发 | 501 | 501 |
| Anthropic Messages | 翻译文本/工具；SSE **全量缓存后**转码 | 原样转发含 SSE | 501 |
| Responses | 非流式基础文本包装；**流式 501** | 501 | 原样转发含 SSE |

因此：Codex 需要 Responses 流式的真实调用时，不能宣称接任意 Chat 上游已经可用。非流式 Responses→Chat 尚无完整工具回环。Chat→Anthropic 仍不是实时逐 token。原生 Messages 目前固定 `x-api-key` 上游认证；仅 Bearer 的服务仍需明确认证模式。模型列表针对非 Chat 上游的发现尚不完整。

## 本轮自动测试

```sh
PATH=${RUST_TOOLCHAIN_BIN}:$PATH \
  cargo test --manifest-path .//Cargo.toml \
  -p agker-agents -p agker-proxy
```

本轮执行结果：agker-agents 28 项、proxy 单元 2 项、proxy loopback 集成 14 项通过。新增覆盖 Codex argv/env、Claude 根地址、拒绝未适配供应商、SSE 分片工具调用、原生两协议转发、错误状态、token 轮换。**没有执行 NAS/真实 CLI/真实供应商验收。**

## NAS 验收步骤（协调者执行，不卸载）

先确认将运行的版本与数据备份，再走已有安全升级流程；不得 `install-local`，不得覆盖用户供应商设置来跑测试。本轮不部署。

1. `curl --fail --silent --show-error http://127.0.0.1:4790/health`：仅证明服务存活。
2. 浏览器打开工作台，在独立验收会话创建每个 Agent。先观察实际 `agents.list` 的 path/version；如已装不重复安装。安装时保存 runtime/stdout/stderr/failed/done 各阶段事件，下载 Node 不算 Agent 安装完成。
3. 在工作台原生凭据终端完成登录（如对应入口未实现，记为阻塞，不能手写另一程序私有 auth 文件）。仅版本显示不得称已登录。
4. Claude + 用户选择的 Anthropic/Chat 供应商：独立项目里请求“列出当前目录，然后回复一个指定标记”；证据需有真实 CLI 版本、所选模型、工具调用/结果/最终文本、供应商访问日志（去密钥）。
5. Codex + Responses 上游：同样做真实工具回合。选 Chat 上游若收到 501，应如实记录“不支持该协议组合”，不得记通过。
6. Gemini 配第三方时应明确不支持；未移植会话协议的七个 Agent 应禁止启动并显示原因。将来 driver 补齐后再逐项执行相同验收。
7. 报告分别记录安装、检测、认证、对话、第三方五列；未经真实验证的格子写“未验”，不由 mock 测试推断。

## 原版依据

只读参考 `antumi-fork/packages/core/src/agents/{codex,pi,dsh,mcode,zcode}` 与 `packages/protocol/src/agents/*`，本轮没有修改原版仓库。

## 第二批：流式协议补齐（2026-12-12）

实现只落在 `agker-proxy` 与代理测试；未改 Agent/网关，未部署。

### 增量 SSE 解码

`agker-proxy/src/stream.rs` 的 `Decoder` 按网络块解码，不再整包等待：

- 未完成的 UTF-8 多字节序列留在尾部，下一块拼接后解码，不会把中文切成替换符。
- 同时接受 CRLF 与 LF；忽略注释行、`event:`、`id:`、`retry:`。
- 一个事件的多条 `data:` 行以换行拼接。
- 上游结束却没有空行时 `finish()` 仍交出最后事件；`[DONE]` 不当作 JSON。
- 客户端中断响应流时，`Body::from_stream` 被丢弃，reqwest 上游流随之关闭；随后代理仍可服务（测试 `streaming_abort_does_not_poison_proxy`）。

### Messages → Chat：增量转码

- `AnthropicStream` 每个上游块即时输出 `message_start`（首个块即发）、`content_block_*`、`message_delta`、`message_stop`。
- 文本块固定 index 0；工具块依次占用后续 index，`input_json_delta` 按分片输出。
- 测试 `first_anthropic_event_arrives_before_upstream_finishes`：上游先发首块、延迟 700ms 再发尾块，客户端**在 500ms 内**收到首个 `content_block_delta`，证明不是全量缓存。

### Responses → Chat：增量转码（Codex 所需）

- `ResponsesStream` 输出标准事件序列：`response.created` → `response.output_item.added` / `response.content_part.added` / `response.output_text.delta` → `response.output_item.done`（消息与每个 function_call）→ `response.completed`（含 usage 与 total_tokens）。
- 工具参数按分片输出 `response.function_call_arguments.delta`，完成事件里的 `arguments` 是拼接后的完整 JSON。
- 上游失败若发生在流中，输出 `response.failed`；请求阶段失败保留 HTTP 状态。
- 测试 `responses_streaming_emits_tool_call_items` 校验了工具 item、参数分片、完成事件与 token 合计。

### 剩余限制

- Chat SSE → Anthropic 仍是文本+工具转码；Anthropic 专有的 thinking、cache 计费字段不保留。
- Chat → Responses 只映射文本与 function_call；内置工具（web_search 等）、图片输出、reasoning item 尚未映射。
- Anthropic/Responses 原生同线透传已是真实流式。
- 以上均为 loopback mock 结果，**不代表真实供应商或 Claude Code/Codex 真机回合通过**；真机验收步骤见上一节。

### 本轮证据

```sh
PATH=${RUST_TOOLCHAIN_BIN}:$PATH \
  cargo test --manifest-path .//Cargo.toml -p agker-proxy
```

结果：库测试 6 项、集成测试 17 项全部通过（其中新增流式首包时延、Responses 工具流、CRLF/UTF-8/断流解码）。
