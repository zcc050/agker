> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 27 · Antumi 原版源码重新同步与差距证据（第二轮）

> 研究者：10路3号。日期：2026-12-13；同步及主要源码核查窗口约 09:29–09:41（Asia/Shanghai）。本轮只做 Git 同步、Markdown 与源码阅读；不实现、不重委派、不运行仓库脚本、不装依赖、不启动产品、不调用模型/外部业务 API、不接触 NAS 或真实凭据。本文不是竞品真机验收、不是 Agker 完成报告。
>
> **结论：需要同时保留原版 upstream 与用户 fork 两个基线。原版新增豆包、小浣熊及若干会话能力，但不包含 fork 的 Web 包；不能把“更新到原版 main”解释成现有 Web 分支可以直接覆盖升级。最重要的对齐单位不是 CLI 名单，而是任务 → 会话 → stage → 原生会话 / daemon 会话，以及独立的已保存智能体 profile。**

## 1. 同步结果与不破坏用户改动的证明范围

### 1.1 三个必须分开的源码身份

| 身份 | 地址/本地路径 | 本轮确定的提交 |
|---|---|---|
| 用户原工作树 | `../antumi-reference`；`origin=https://github.com/zcc050/antumi.git`；当前 `main` | `1b4869d0ff76986b16ee40c89d2fd1d0778d7a42`，2026-12-10 09:26:12 +08:00 |
| 刷新的 fork 远端基线 | `origin/main`，fetch 后未前移 | 同上 `1b4869d0ff76986b16ee40c89d2fd1d0778d7a42` |
| 原版当前默认分支 | `https://github.com/flyhero/antumi.git`；新增 remote 名 `research-upstream`；默认 `main` | `5f88e6df5caa19505244e0f3c6c93e9cb68d0fe2`，2026-12-12 22:39:14 +08:00；`fix(core): advance squads when only background work remains` |

原版身份来自 fork `README.md:9-10,166-178` 的 release/download 链接，并通过 Git `ls-remote --symref ... HEAD` 验证默认分支和提交。未使用缺失的 `gh`，也没有绕过它调用 GitHub API。

- 共同祖先：`a67881030915dbee02cf77e3050c06cbda708803`。
- `git rev-list --left-right --count origin/main...research-upstream/main` 实际输出 **`10 132`**：fork 独有 10 个提交，原版独有 132 个提交。**这是分叉，不是 fork 单纯落后 132 个可快进提交。** 数量包含 merge/等价开发提交，不是 142 项产品功能。
- 独立研究 worktree：`.//.tmp/research-round2/antumi`，**detached HEAD 固定在原版 `5f88e6df`**。
- 原版 `package.json:3` 自报版本 `0.23.2-beta.2`；这只是源码版本字段，不等于本轮验证了对应 release 包或全平台兼容性。

### 1.2 实际执行的 Git 写操作

目标路径开始不存在，先检查后创建；没有覆盖已有目录。只执行：

```bash
git -C ../antumi-reference fetch --no-tags origin
git -C ../antumi-reference remote add research-upstream https://github.com/flyhero/antumi.git
git -C ../antumi-reference fetch --no-tags research-upstream
git -C ../antumi-reference worktree add --detach .//.tmp/research-round2/antumi research-upstream/main
```

这些操作更新 Git refs/objects、remote 配置和 worktree 管理信息；**没有** `reset`、覆盖式 `checkout`、`pull`、merge、stash、clean、提交或 push。开始与后续检查时原树 HEAD 均为 `1b4869d`，后续 `status --porcelain` 仍有 **57 项**改动/未跟踪路径；它们包括 Web 网关、浏览器通知、剪贴板和 CLI 安装等大量用户改动。本轮没有对这些文件执行写入，也没有读取真实运行配置/凭据。状态计数与 HEAD 只证明这些维度未变化，不能替代未采集的全树字节哈希。

同步完成后已立即向 main 报告 worktree、两端提交、分叉计数和新增驱动路径。源码产出仅本文；独立 worktree 是用户指定的研究材料，不是实现交付。

### 1.3 fork 独有功能不可被 upstream 掩盖

`git diff HEAD...origin/main --stat`（在原版 worktree）显示 fork 独有侧共 20 个文件，包含：

- `packages/web/{README.md,gateway.mjs,index.html,package.json,src/entry.tsx,src/protocol-shim.ts}`；
- `packages/desktop/web.vite.config.ts`；
- `packages/core/src/agent-cli-{catalog,download,download-service}.ts` 及下载测试、RPC/UI 接入。

`git ls-tree --name-only 5f88e6df packages/web` 没有结果：**新原版没有 `packages/web` 目录**。此前 `07-full-parity-baseline.md:18-26` 把“原版 Web 共用真实 renderer”当依据，其实际来源是用户 fork；应保留该实现价值，但必须更正来源称谓。fork 的已提交 Web 与原脏树中的未提交安全/浏览器适配也不能混为同一版本。

后续若要移植新原版能力，应先比较 fork 的 Web/安装扩展，再逐项适配；本轮没有实施合并方案。

## 2. 许可证与引用规则

两端 `LICENSE` 经 `git diff --quiet origin/main HEAD -- LICENSE` 比较无差异，原版为 **Apache License 2.0**（`LICENSE:1-3`）。根树本轮只发现 `LICENSE`，未发现根 `NOTICE`；不能因此推断嵌套素材、字体、图标或第三方包没有独立许可。

- 分发条件见 `LICENSE:89-123`：提供许可证、标明改动、保留适用的版权/专利/商标/归属；若被复用作品带 NOTICE，要遵守其传递要求。
- 商标不随版权许可一并授权，见 `LICENSE:137-141`。产品改名不等于可以删掉来源归属；不把 Antumi 的标识当作 Agker 自有资产。
- 本文的 `U:` 路径均相对独立原版 worktree（固定 `5f88e6df`）；`F:` 相对原 fork 的已提交 `origin/main=1b4869d`；`A:` 相对 `./`。
- 可复核源码链接模板：`https://github.com/flyhero/antumi/blob/5f88e6df5caa19505244e0f3c6c93e9cb68d0fe2/<路径>#L<行号>`。
- Agker 由其他协作路并行修改，本文对 `A:` 的判断是**读取时快照**，不是冻结后的最终代码结论；新增文件未运行测试，不记为“已验收”。

## 3. 已读 Markdown 与证据权重

读过用户现有的 `05-agent-manager.md`、`07-full-parity-baseline.md`、`10-persistent-sessions-task-workflow.md`、`23-collaboration-appearance-mobile-acceptance.md`，并对照原版 `README.md`、`AGENTS.md`、`docs/ARCHITECTURE.md`、`docs/MOBILE.md`、`DESIGN.md` 及下列实现。

证据顺序：**固定提交上的实现/协议 → 相应 fixture 与测试源码 → 同提交文档 → 旧本地研究描述**。测试文件存在不代表本轮跑过，更不代表真实 CLI 或供应商通过。旧文档中的缺失不能直接抄成今日缺失。

已发现明确文档漂移：`U:docs/ARCHITECTURE.md:107` 仍写“重做新建继承任务”，但 `U:packages/core/src/task-service.ts:709-725` 已改为保留同任务与聊天的原地重做；下面以实现为准。

## 4. 真实任务 → 会话 → stage → 进程的边界

### 4.1 不是一个 sessionId 包办所有层

| 对象 | 实际持有的数据/关联 | 原版证据 |
|---|---|---|
| Task | 标题、要求、状态、项目/工作树/起点、依赖、Agent/profile/squad、计划、历史重做；开始后有 `conversationId` | `U:packages/protocol/src/task.ts:72-86,104-149` |
| Conversation | 用户看到的持续聊天；可标 `taskId`；当前进程会话与聊天活动是运行态，不是任务最终验收 | `U:packages/protocol/src/conversation.ts:37-113` |
| ConversationStage | `id/conversationId/agent/backend`；原生 `providerSessionId` 与 daemon `sessionId` 分开；序列、开始/结束、退出码、route/account | `U:packages/protocol/src/conversation.ts:193-216` |
| ChatHost / ChatDriver | adapter 工厂选择解析器；将协议帧化为文字、工具、权限、计划、回合等项目，重放日志恢复显示 | `U:packages/core/src/chat-host.ts:132-133,459-492`；`chat-driver.ts:149` 起 |
| daemon | 持有管道进程和 PTY、输出缓冲及退出状态，独立于 desktop/core | `U:packages/daemon/src/session-host.ts:12-23,40-54,76-110` |

`providerSessionId` 是 CLI 的原生上下文身份；daemon `sessionId` 是进程/传输身份；`stageId` 是 Antumi 持久化阶段身份。网关重启、CLI 重启、移交和换账号都不能靠“最后一次 session”猜测续接。

### 4.2 任务的执行和人工验收

- `TaskService.start` 自己重新读 profile、依赖和当前任务，用 `checkStart` / `checkScheduleTask` 判断，不信按钮是否可点：`U:packages/core/src/task-service.ts:760-788`；profile 解析入口在 `:267`。
- 未满足依赖时可只读规划；可执行时创建任务 worktree，权限与计划不是普通字符串状态按钮的别名。产品说明见 `U:docs/ARCHITECTURE.md:89-98`，实现沿 `TaskService.start`、`startTaskChat` 跟踪。
- 提交验收与 Agent 退出分开；`TaskService.submit` 写入新的 review notice，见 `U:packages/core/src/task-service.ts:1089-1101`；任务状态定义见 `U:packages/protocol/src/task.ts:14-19`。
- `resumeChat` 是任务会话的继续入口，`U:packages/core/src/task-service.ts:935-953` 检查 task ↔ conversation；不能用普通 `conversations.continue` 绕过任务约束。

### 4.3 重做语义：必须纠正旧基线

最新实际实现 `U:packages/core/src/task-service.ts:709-725`：

1. 校验 `checkRedo`，通过同任务启动互斥链；
2. 取消团队、停止该任务的 Agent；
3. `restartBranches` 保留旧尝试分支；
4. 在原 Task 的 `attempts` 追加 `{reason, branches, at}`；
5. **同 task id、同聊天继续存在**，状态回 `pending`、清计划与 awaitingInput，下一次 start 以新的尝试开展。

`TaskAttempt` 不是完整 run/session 实体，仅含原因、各仓库保留分支和时间：`U:packages/protocol/src/task.ts:63-70`。旧 `derivedFrom` 仍为兼容读取而保留（`:125-130`），`TaskService.previousAttempt` 优先最新 attempts，才回看旧 predecessor（`task-service.ts:1376-1382`）。不能从旧 `derivedFrom` 存在就断言当前 redo 会建新任务。

### 4.4 续接必须绑定目录、账号、路由与后端

`U:packages/core/src/conversation-service.ts:2140-2197` 的真实判断同时检查：

- adapter 是否允许 native resume、原生会话是否丢失；
- 工作目录是否变化及 `folderBound`；
- route/backend/account 是否仍匹配；
- profile 指令更新是否需要换原生会话；
- preassigned ID 是否真正已有 provider 消息。

不满足时不冒充原生续接，而是生成权限为 0600 的交接文件，建新 stage。`:2296-2359` 再组装 cwd/附加目录/只读路径/MCP/技能/权限/provider/account，交给 adapter 产出真实命令；不是把这些塞在 prompt 里就算支持。

### 4.5 Agker 的现有能力不能清零，也不能夸大

- `A:docs/10-persistent-sessions-task-workflow.md:9-28` 已记录网关持有运行、SQLite 事件、幂等、重启标中断、Claude/Codex 原生恢复和人工任务审批；本轮没有重跑该记录。
- 读取时 `A:crates/agker-web/src/conversation_runtime.rs:489-550` 已按 conversation 私有 HOME、项目 cwd、provider route scope 决定 resume；旧 `07` 所写“每轮 cwd:None/完全无 resume”已不能当现状。
- 正在新增的 `A:crates/agker-store/src/task_conversations.rs:23-50` 显式保留 `taskId/conversationId/runId/kind/source`，不会用标题推断关系；`:52-65` 区分讨论/执行/协作，`:102-104` 说明新建讨论不授权执行。本轮仅看见源码，**不宣称该轮已完成或过测**。
- 仍应区别“保存 run/event + 重启标失败”与“独立 daemon 接管原进程并补播”。后者是原版进程架构能力；`A:docs/10…:55-58` 自己仍明确未覆盖。

## 5. Agent profile 不等于 CLI Manager，也不等于团队步骤角色

原版保存的 profile schema 在 `U:packages/protocol/src/agent-profile.ts:18-93`，包含名称/职责/指令、底座 CLI、模型与服务商、能力/权限、技能/MCP、可委派对象、项目、归档和常驻会话指针。CLI 的 descriptor/adapter 是执行机制，profile 是用户持久身份，两者不能用同一个“已安装 Agent”列表替代。

| 能力 | 实际实现 | 对齐要求 |
|---|---|---|
| profile 保存 | `U:packages/core/src/agent-profile-service.ts:113-142` 检查重名、自调用、渠道可用性，保存权限/分组并广播；`agent-profile-store.ts:6` 起为独立 store | 不能仅保存 role 文本；字段与依赖应有独立实体和校验 |
| 常驻会话 | `agent-profile-service.ts:173-219` openHome 按 profile 串行避免重复，`deferStart` 首消息才启动、标题/项目/模式取 profile、置顶；resetHome 归档旧聊天再建新入口 | “常驻”不等于进程永不退出；固定入口和进程生命周期必须分开 |
| 配置下一轮生效 | `agent-profile-service.ts:144-160` 只在空闲且不等消息时停旧进程；`conversation-service.ts:2140-2197` 决定 native resume 或交接 | 改指令不应杀正在执行的回合，也不能声称重启必然替换 CLI 已冻结的原生系统提示 |
| 编辑器分区 | `U:packages/desktop/src/renderer/src/agent-page-sections.ts:1-29` 固定 `config/home/work/routines/channels/memory`，按真正能力门控，不因空数据消失 | 配置/状态/工作/记忆分开；列表管理不是 profile 管理 |
| 委派管理 | `U:packages/core/src/agent-profile-service.ts:447` dispatch，`:683` resume；`U:packages/protocol/src/agent-profile.ts:161-250` 调用快照、attempt、redirect、续跑规则 | 临时步骤角色不是可复用身份，也不是并行委派、成员提问或权限审批机制 |

与当前 Agker 的差距：`A:dist/index.html:126-129` 的“智能体”页实际是 CLI 安装/检测/对话驱动表；`A:crates/agker-web/src/collaboration_runtime.rs:1-2,33-53` 是每步新会话的顺序职责交接，并有独立持久运行/人工验收，不能因此宣称已实现上述 profile/home/memory/委派模型。当前 `A:crates/agker-store/src/lib.rs:5-20` 的模块清单与既有 store 也不是原版 `AgentProfileStore` 的移植。后续可保留顺序交接作为一种工作流，但应另定义已保存身份和版本快照。

## 6. driver：已安装、能启动、能对话、能恢复要分列

### 6.1 当前原版注册面与驱动家族

`U:packages/protocol/src/agents/index.ts:32` 和 `U:packages/core/src/agents/index.ts:37` 注册 **22 个 kind**：README 的“二十种”已落后于新增豆包/小浣熊。这里仅是注册数量，不能当真实环境 22/22 通过。

| 家族 | 固定源码入口 | 不能抹平的差别 |
|---|---|---|
| Claude | `U:packages/core/src/agents/claude/claude-adapter.ts:15-21` → `ClaudeStream` | stream 协议；可预分配原生 ID；folder bound；quick one-shot 与完整双向聊天不同 |
| Codex | `U:packages/core/src/agents/codex/codex-adapter.ts:26-53` → `CodexAppServer` | app-server；非 folder bound；支持原生 fork；profile 指令更新可要求 renew，而非仅 `exec --json` |
| ACP | OpenCode/Kimi/Gemini/若干其他 adapter → `agents/acp/acp-driver.ts` | 统一传输和生命周期，方言负责模式、工具名、目录、恢复、错误和模型目录 |
| Pi | `U:packages/core/src/agents/pi/pi-adapter.ts:43-50` → `PiRpc` | 自有 RPC，与 ACP 不是相同包络 |
| ZCode | `U:packages/core/src/agents/zcode/zcode-adapter.ts:22-30` → `ZCodeAppServer` | 另一套 app-server、folder bound、rewind 限制 |
| DSH | `U:packages/core/src/agents/dsh/dsh-adapter.ts:15-20` → ACP；`dsh-command.ts:47-56` | 实际命令 `dsh --profile antumi`，附 runtime/provider 环境，不能以“ACP”推导成 `dsh acp` |

公共契约见 `U:packages/core/src/agents/agent-adapter.ts:13-70,175-178`：明确 resume/cwd/额外项目、只读/规划、MCP/技能、provider/account、native memory/history。`ChatHost.createDriver` 只查 adapter，不在各页散落按 Agent 名字拼参数（`chat-host.ts:132-133`）。

### 6.2 OpenCode：源码核实的是 2.x ACP，不是猜 print

- `U:packages/core/src/agents/opencode/opencode-cli.ts:30-34,53-57` 检查 major ≥ 2；2.x 的 config/ACP 与 1.x 不同。
- `opencode-adapter.ts:55-65` 启动 `opencode acp`，注入 `OPENCODE_CONFIG_CONTENT`、关闭自动更新，provider key 经独立环境传入。
- `:71-79`：会话 folder bound、nativeFork latest、可消息/文件 rewind，Antumi 自己处理其 MCP 命令审批。
- `:88-102`：开聊前必须等 Antumi MCP 已列出并留工具加载稳定时间，失败报 `opencode-mcp-unavailable`；“进程起来了”不等于可带工具发首条消息。
- `opencode-acp.test.ts:118-129` 验证 session/load 响应可只含 config、不再返回 sessionId；`:184-198` 有真实录制会话/恢复回放；`:200-210` 插话依 initialize 扩展开放（注释和测试指向 2.3 起）。

本轮没有运行真实 OpenCode；上述为版本门、adapter 和 fixture 的静态证据，不是本机安装版本证明。

### 6.3 Kimi：Node CLI ≥ 2.3.2，session/load 有明确 fixture

- `U:packages/core/src/agents/kimi/kimi-cli.ts:19-24,43-48` 明确 Node.js ACP 实现，最低 2.3.2；包名在 `:66-68` 为 `@moonshot-ai/kimi-code`。
- `kimi-adapter.ts:24-30`：`new AcpDriver(kimiDialect)`、`kimi acp`、folder bound、**不做 native fork**，原因是原生 fork 会保留旧 MCP 会话授权。
- `kimi-dialect.ts:6-24` 映射 ask→default、plan→plan、auto→auto、bypass→yolo，并解释 AskUserQuestion/ExitPlanMode 权限帧。
- `kimi-adapter.ts:47` 串行回合、取消后限时退出、restart retry、拒绝理由作为消息；不能用一次 stdout 结束推断完整生命周期。
- `kimi-acp.test.ts:12-13,46-74` 引用官方会话/恢复录制，断言 `session/load` 带 cwd、原 sessionId、额外目录和 MCP；`:140-151` 要求丢失原生会话可见失败，不能静默开新会话。

这些证据比“所有 CLI 都支持 `-p --output-format stream-json`”强；本轮没有找到并核实可替代完整驱动的 Kimi print/stream-json 合同，因此不提供猜测参数。

### 6.4 ACP 恢复与回合终态的最小正确合同

`U:packages/core/src/agents/acp/acp-driver.ts`：

1. `:374`：initialize，protocolVersion 1；不启用自身不实现的 fs/terminal 能力。
2. `:382-404`：握手完成才 new/load/resume/fork，传 cwd、恢复 ID、MCP、目录；不能 resume 时明确启动错误。
3. `:1045-1062`：读取 `agentCapabilities.loadSession` / `sessionCapabilities.resume` / additionalDirectories/fork/steering，才决定方法；不是所有 ACP 都支持相同扩展。
4. `:1068-1074`：新建必须得到 ID；恢复应答没 ID 才继续用已知原 ID。
5. `:1031-1040`：仅特定 resume 错误可 fallback 一次 load；丢失会话、认证错误与普通启动错误分开。
6. `:701-704`：load 阶段重放历史不能重复记为新消息/工具。
7. `:1093-1110`：prompt 完结要检查 stopReason、refusal、provider error，区分 completed/failed/interrupted，不能仅凭 exit=0。
8. `:1585-1659`：request_permission 对应真实 requestId/选项、只读写入限制与批准卡；没有实现交互时应明确限制，而不是默认 allow。

### 6.5 相对 fork 新增的两种 driver

| 新增项/提交 | 关键文件与已知限制 |
|---|---|
| 豆包 `af579733`；后续 `c3c47f5c`、`be7d9261` 修认证提示/MCP 启动 | `U:packages/core/src/agents/doubao/doubao-adapter.ts:7-26`：`doubao acp serve`、`DOUBAO_CLI_NO_UPDATE_CHECK=1`；`:18-20` 暂不向 session/new 给 MCP（Windows 启动失败原因未明）；`:29-54` 仅列 win32-x64/darwin-arm64/linux-x64 包平台、三种模式、folder bound。注释明确 load 而非 resume；不能写成完整 Antumi 工具面已支持 |
| 商汤小浣熊 `973730a3`；后续 runtime 检测、安装路径、权限提示修复 | `U:packages/core/src/agents/raccoon/raccoon-adapter.ts:10-21,31-40,43-74`：内部 box-agent bridge、preferResume、MCP 经私有 config、BOX_AGENT_HOME；box-agent 1.0.8 即使默认模式也可能无询问执行 MCP，因此 Antumi 自己审批其终端工具；不做原生 fork |

新增路径还包括 `raccoon-bridge.ts`、`raccoon-home.ts`、`raccoon-models.ts`、`raccoon-runtime.ts` 及各自测试、`U:packages/protocol/src/agents/{doubao,raccoon}.ts`。豆包是现成 ACP 入口，小浣熊需要桥接应用运行时；安装策略不能都填一个未经核实的 npm 包。

其他 upstream 差异可跟进：`4c073b13` Hermes provider/历史导入、`de323952` Codex 会话速度档、`298aa96b` Codex 技能、`99060f8c` CodeBuddy 浏览器登录、`787e9661` WorkBuddy rate limit/额度区分。这里只标源码更新线索，没有替它们声明本轮验收。

### 6.6 Agker 快照差距

读取时 `A:crates/agker-agents/src/launch.rs:44-60` 仅 claude/codex/gemini 为 conversation_adapter，claude/codex 有 native session/provider adapter；`:8-9,152-163` 明确 ACP/Pi/DSH/ZCode 未移植。这个诚实边界应保留，不能拿安装目录项补足支持数量。其他路正在做驱动扩展，应在最终冻结后重读 capability 与实现，而不是沿本文旧快照做完成率。

后续最小验收应分列：版本门 → argv/env → initialize → new → 两轮/原生 ID → 重启后 load → 错误/取消 → 权限拒绝不执行 → 模型目录/切换 → provider 隔离。没有真实登录/模型时可验 fixture，但状态只能写“协议夹具通过/待真实服务验证”。

## 7. 桌面分区、主题与手机：不能只比颜色

### 7.1 桌面工作台是多层职责，不是五个静态页

`U:packages/desktop/src/renderer/src/App.tsx:147-205` 的组合包括设置、侧栏、侧栏任务、总览、智能体、任务/会话/群聊/分屏及右工具 dock。应拆开看：

- 全局导航与会话列表；
- 当前任务/会话主工作区，消息、过程、输入/审批 dock；
- 当前对象检查器（计划/变更/委派等）；
- 右侧通用工作工具（文件、Git、终端、端口；内置 Electron 浏览器按用户排除项处理）。

`U:packages/desktop/src/renderer/src/components/UtilityPanelDock.tsx:14-17,83-109` 真实导入 Terminal/Ports/Files/Git，工具最多两块上下堆叠，可拖动比例、最大化；`:47-67` 有键盘与 aria separator。把四个工具删掉不能归因于去 Electron，它们的核心能力不在 Electron 主进程。

`U:DESIGN.md:125-139` 区分阅读 800 / 表单 896 / 全局 1152 / 看板铺满；`:179-187` 分屏有当前列、非当前列折叠输入、最小列宽与键盘列号；`:189-207` 侧栏折叠、任务/会话分组、状态汇总和固定智能体。只改主题而不恢复这些对象/布局，不叫对齐工作台。

### 7.2 任务必须进入统一会话导航，但保留对象身份

`U:packages/desktop/src/renderer/src/conversation-list-items.ts`：

- `:12-29` ListItem 是 conversation / discussion / task 三种联合类型；任务行 id 仍是 Task，活动来自其 Conversation。
- `:37-47` Task done/abandoned 才进入归档，不独立归档任务的聊天；更新时间取 task/chat 较新者。
- `:70-95` 等待审批、异常、新回复、运行数独立汇总。
- `:108-125` 可按 project/agent/status 分组；`:130-141` 任务行以 conversationId 作为来源键，把其委派/衍生关系挂回任务。
- `:162-181` pinned 独立居前，项目组可嵌 lineage，搜索扁平化，不能把“同项目”误认为“同任务”。

Agker 当前 `A:dist/lib/conversation-list.js:92-123` 从 list/configuration/latest run 另读项目/活动，再读任务审批提示；`A:crates/agker-store/src/task_conversations.rs:23-50` 新关系投影是正确演进方向，但它不是上述全部 UI 的完成证据。关系来源应是明确外键/执行审计，不是标题或最后一个 run 指针。

### 7.3 外观已有部分接近，但阅读系统还有差距

原版五配色在 `U:packages/desktop/src/renderer/src/palettes.ts:4`，语义变量在 `styles.css:6-90,95-242`，明暗在 `:270-277`。设计原则要求内容优先、灰阶、动作色、语义令牌、不只靠颜色传状态（`U:DESIGN.md:9-18`）。

- `U:preferences.ts:40-50` 分开 system/light/dark、palette、Markdown theme/theme packs。
- `:76-99` 分开 terminal 字号/行距、代码/CJK 字体、chat 字号/行距/段距/字体、阅读宽度 narrow/medium/full。
- `U:DESIGN.md:157-174` 的工具时间线、成品不折叠、后台任务、记忆确认/审批 dock 是内容结构，不是换一套 CSS 能完成。

Agker 已有 `A:dist/lib/appearance.js:2-24` 五配色、明暗、密度、字号、对比度、reduced motion、消息宽度、圆角及预设；不能继续写“没有外观设置”。但单一 fontScale/两档消息宽度还不是原版独立阅读/终端/Markdown 主题体系。壁纸、宠物、语音等按用户已排除项，不拿它们制造无关差距；图标/字体/主题包复用另核许可。

### 7.4 原版手机是另一客户端与授权协议，不是桌面缩窄

原版结构说明 `U:docs/ARCHITECTURE.md:48-49,68-70`：Android React Native/Expo 与鸿蒙 ArkTS 经独立 gateway 连接 core。移动信息架构由 `U:packages/mobile/src/home-tabs.ts:4-24` 固定 conversations/tasks/agents/me；对应 screens 是各自窄屏流程，不是将桌面三栏整体塞进 390px。

安全和授权有实际实现，不仅文档声明：

- `U:packages/core/src/mobile-service.ts:306-322` 生成 32 字节随机 pairing PSK、过期时刻与设备配对码；`:330-345` 桌面确认后保存设备公钥/权限；`:349-365` 权限变动立即更新当前连接、撤销立即标 revoked。
- `U:packages/protocol/src/mobile/noise.ts:7-21,154-187` 实现 Noise XX/配对 XXpsk3（25519/ChaChaPoly/BLAKE2s）。本轮没做密码学独立审计，不等于为实现安全性背书。
- `U:packages/protocol/src/mobile-access.ts:4-8,45-95,120-123` 是默认拒绝的方法 allowlist，明确 view/operate。profile 可读但不能远端保存新 profile；openHome 只能返回已有入口，见注释 `:45-47`。
- `U:packages/core/src/rpc-server.ts:124-129,176-179` 在 handler 前拒 revoked/未允许方法，并过滤通知。
- `U:docs/MOBILE.md:101-122` 明确授权在 core，gateway 不是同用户权限隔离；`:144-148` 描述自有服务器 bridge。公共中转不是现成可替用户开通的第三方服务。

Agker `A:dist/lib/mobile.js:1-3,39-52,94-109` 是浏览器布局/焦点/VisualViewport 模块，源码自己写明“no network, storage or app state”；`A:docs/23…:38-45,97-101` 也明确响应式不是原生客户端、设备配对或安全公网授权。两者均有价值，但不是同一功能层。后续远程访问可沿单独部署研究继续，不能把 HTTPS/Cloudflare 可访问等同设备身份或应用级 E2EE。

## 8. 下一阶段优先级与可核验交付（本轮未实现）

| 优先级 | 应交付的合同/验证 | 不能冒充通过的替代物 |
|---|---|---|
| P0 | task/conversation/stage/native session/daemon session 术语和 ID 分开；执行/讨论/协作关系持久来源；跨 run 历史可导航 | 标题命名、最后一个 run、把所有 sessionId 合并 |
| P0 | OpenCode/Kimi 按核实版本与 ACP 握手，恢复能力动态检查，错误/权限/取消显式 | 仅 npm install 成功、猜通用 print 参数、无交互时自动 allow |
| P0 | 当前恢复 scope 与独立配置保留，目录/路由/账号变化不能串原生上下文 | 刷新后看得到旧文本就称模型记得上下文 |
| P1 | 已保存 profile/常驻入口与 CLI Manager 分开；字段/依赖/版本快照独立 | 团队 role 字符串、CLI 目录项、创建 profile 就启动进程 |
| P1 | 统一任务/会话导航与对象检查器；文件/Git/终端/端口按真实后端能力接入 | unknown-method 用空数组消除、隐藏入口后宣称对齐 |
| P1 | 保留已有外观，同时补阅读/内容结构；至少检查明暗、窄屏、最大字号、审批与键盘 | 只比较五种配色数量、静态截图替代操作 |
| 独立工程 | 移动设备身份、配对/撤销、core allowlist 与远程传输分别设计/验收 | 响应式页面或公网反代冒充原生/端到端安全手机端 |

### 最小后续场景

1. 同 Task 第一次执行 → 待人工验收 → 原地重做，旧分支/原因、同任务历史与新尝试可追踪；旧回调不能完成新 run。
2. 安装但未登录/版本不兼容/模型目录为空，三种错误分别呈现；不写“就绪”。
3. OpenCode/Kimi 在无副作用 fixture 下 new→两轮→保存原生 ID→进程重开 load→历史不重记；缺失 native session 必须提示，不偷偷新开。
4. 只读与权限询问不能退化为 prompt 中的“请只读”；没有实现审批就标受限，拒绝后不执行。
5. profile 改指令、工作中的回合继续；下一轮按适配器要求刷新/交接，旧常驻入口仍可追溯。
6. 桌面任务行/普通会话/团队步骤的身份和菜单正确；项目分组、搜索、归档、不同尝试不混。
7. 390px、横屏、键盘压缩高度和最大字号仍可发送/审批；这只算浏览器移动验收，不算真手机或配对验收。

## 9. 本轮交付与明确未做

- 已交付：两端 Git commit 与分叉证据、独立原版 detached worktree、驱动/任务/profile/桌面/手机源码证据与本文。
- 未做：运行仓库脚本、pnpm/npm/cargo 测试或构建、安装 Agent/依赖、真实登录/模型调用、浏览器启动/截图、NAS 升级、凭据迁移、网络/中转配置、源码实现、Git 提交或推送。
- 不再把旧报告中的“无会话恢复”“无外观”“重做创建新任务”“原版自带 Web”等结论无条件沿用；也不因其他路正在新增实现就先写“已验收”。最终验收需针对冻结代码、真实日志和独立复核重新收口。
