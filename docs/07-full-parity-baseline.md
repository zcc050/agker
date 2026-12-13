> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# Antumi → Agker 全量对齐基线与可执行验收清单

> 历史基线版本：Agker 0.1.6-2 对照本机 `antumi-fork`；原始核查为 2026-12-11。**第 2～4 节保留历史缺口快照，不得把旧“缺失”直接当作今日现状**；最新实现与未完成边界见第 7 节及 `11/12/13` 专项整改文档。本文不是完成报告；新增实现必须有代码与验收证据。
>
> **整体结论：全量对齐未完成，产品验收不通过。** `06-milestones-status.md` 中的历史“完成”只能说明当时列出的局部测试，不能据此宣称 M1～M5 或全产品完成。本文的准入标准优先于那些被降低的自验收口径。

## 1. 授权范围与不可削减的交付条件

- 用户确定保留：核心工作台、Agent 接入、模型接入、周边能力；采用 Rust 后端。不能把换语言解释成删除功能或重做缩水 UI。
- magpie 按用户后续要求**后置**，不因它后置而删掉第三方模型、多协议、Agent 适配、额度/用量和配置能力。
- 明确排除 Electron 专属：内置 Electron 浏览器、系统文件对话框、桌面自动更新、角标、壁纸、宠物、语音。Web 文件浏览/上传、终端、Git、端口、浏览器通知、插件自绘页不是这些排除项。
- 安全/多租户可后置，不代表可以去掉原有 RPC 凭据、路径边界、命令所有权、密钥脱敏、插件权限与数据保护。基础单用户边界属于可发布门槛。
- 不卸载现有 NAS 应用做“升级验证”，不删除业务数据或修改系统网络；安装/升级须验证保留数据。不能拿卸载重装冒充升级。
- 不写入或输出用户密码、API key、session token；测试数据与真实数据隔离；模拟上游结果不得列为真实服务商通过。

## 2. 已核查的事实与复用决策

### 2.1 用户 fork 的 Web 已复用真实工作台，不是空壳

> 来源更正（2026-12-13）：本节 Web 证据来自用户 fork `zcc050/antumi`，不是新同步原版 `flyhero/antumi`。原版 `5f88e6df` 没有 `packages/web`；fork 与 upstream 已分叉，不能覆盖式同步。详见 `27-antumi-source-refresh.md`。本节其余计数仍是历史快照，不当作当前数量。

- `antumi-fork/packages/web/README.md:3`：Web 使用真实 `packages/desktop/src/renderer`。
- `packages/web/src/entry.tsx:148`：动态加载 `../../desktop/src/renderer/src/main`。
- `packages/desktop/src/renderer/src/App.tsx`：`OverviewView`、`SourceInboxView`、`TaskBoard`、`RoutinesView`、`DiscussionView`、`AgentsView`、`SettingsPage`、`UtilityPanelDock` 等实际入口。
- `packages/desktop/src/renderer/src/components/UtilityPanelDock.tsx:14-17`：终端、端口、文件、Git 共用工具面板；不是 Electron 专属能力。
- `DESIGN.md:9-18`：内容优先、灰阶、单一动作色、语义颜色、键盘焦点、减少动态效果；`DESIGN.md:125-137`：页面宽度；`DESIGN.md:142-187`：过程时间线、文件、审批、分屏等。

**决策：先保存成熟 renderer 的结构、样式、状态和交互，再适配 Rust。** 可以复制/迁移并彻底改名，不应继续用五页静态原型替代原版。保留源许可证/NOTICE，不把版权归属当“旧品牌残留”删除。

### 2.2 当前协议并不兼容，不能仅拷贝前端后宣称完成

核查时的静态提取：

| 项目 | 数量/内容 | 解释 |
|---|---|---|
| 原版 `rpcMethods` | 508 个请求方法、53 个方法域 | 来自 `rpc.ts` 注册表静态计数；包含排除或未单独约定的能力，**不是功能完成率分母** |
| 原版 `rpcNotifications` | 71 个通知、39 个通知域 | 必须与请求分开统计 |
| 当前 Agker | 60 个静态分派候选 | `scripts/framework-inventory.py` 自动提取，包括运行时方法；不是全都与原版兼容 |
| 后端新增 | 6 个经过契约测试的方法 | `settings.get/set`、`conversations.rename/archive/delete/search`；不等同原版全域方法完成 |
| 原版协议版本 | `PROTOCOL_VERSION = 20` | `protocol/src/rpc.ts:74` |
| 当前 Rust 协议版本 | `PROTOCOL_VERSION = 1` | `agker-protocol/src/lib.rs:4`；不是兼容声明 |

0.1.6-2 历史快照的 20 个方法（不含后续新增）：

```
agents.install, agents.list, agents.log, agents.uninstall,
chat.send, conversations.create, conversations.list,
messages.append, messages.list, provider.get, provider.set,
squads.create, squads.list, squads.send,
tasks.children, tasks.create, tasks.delegate, tasks.list, tasks.run, tasks.setStatus
```

名称交集：`conversations.create/list`、`squads.create/list`、`tasks.create/list`。例如原版 `conversations.send`、`conversations.messages` 不等于当前 `chat.send`、`messages.list`；原版 `squads` 的规划/调度也不等于当前按列表依次执行 Agent。

**适配要求：** 建立 typed 协议和能力协商；前端依赖的方法必须实现或有明确适配。禁止只返回空数组/`{ok:true}`来消除 unknown-method，再把“能打开”列为通过。未支持入口不能误导可用，但隐藏不代表对齐完成。

### 2.3 当前实现的实质边界

- `agker-store/src/lib.rs:5-47`：只有 conversations/messages/tasks/squads/squad_members/settings 六张表；不是原版数据库迁移。
- `agker-web/src/main.rs:420-589`：当前分派；大部分原版方法不存在。
- `agker-web/src/main.rs:654-663`：每轮只传 prompt，`cwd: None`；`launch.rs` 无 resume/session 参数；当前存下消息不等于给 Agent 保留上下文，也没有项目执行目录契约。
- `agker-agents/src/launch.rs:8-10,126-130`：kimi/codebuddy/opencode/pi 仍明确 unsupported；6 种 CLI 有启动 profile 不等于 6 种已真机验收。
- `agker-proxy/src/routes.rs:93,125,153,234,245`：Anthropic 上游、Responses streaming 明确未实现；不能写“三协议全对齐”。
- `agker-agentd/src/lib.rs:23-57`：是进程管道封装，`kill_on_drop(true)`；没有独立 daemon 的重连/PTY/恢复语义。
- `agker-web/src/main.rs:127-132`：`/session`直接给 token，`/rpc`升级函数未校验 token/Origin。原版 `AGENTS.md` 要求 core token；不能因为多用户后置忽略基本单用户访问边界。

## 3. 优先级、状态与证据规则

- **P0：发布阻断**：数据保护、访问边界、真实 Agent/模型回合、持续会话、可用项目目录、前端与协议契约。
- **P1：全量对齐必做**：下面所有已约定的核心工作台与周边功能。P1 不表示可在“全量完成”之后再做。
- **P2：显式后置/范围待核准**：magpie；原版扩展面（来源收件箱、PR、绘图/视频等）先保留清单，不擅自认定可以删除，也不无证据扩成已承诺功能。
- **排除**：仅用户明确去掉的 Electron 专属能力。
- 状态仅为：缺失、部分、代码存在/未验收、模拟通过、真机通过、显式后置/排除。不能把这些压成一个“完成”。
- 每项通过必须具备：原版行为证据 → typed 契约 → 实现 → 自动化测试 → 实际 UI 操作 → 打包后 NAS 操作 → 数据/异常回归。涉及外部服务的凭据不足时标阻塞，不能改用 mock 后标真机通过。

## 4. 差距矩阵（原版证据均相对 `antumi-fork`；当前证据相对 `agker`）

下表“验收”引用第 5 节的可执行命令/操作场景。命令可运行不代表当时已执行；本文没有跑编译或修改应用。

### A. UI 页面与交互

| ID | 能力/原版源码证据（文件、符号） | 当前状态/缺口 | 级别 | 验收 |
|---|---|---|---|---|
| U01 | `App.tsx`、`Sidebar.tsx`、`SidebarNavigation.tsx`；总览/收件箱/定时/Agent/任务/会话/设置 | `dist/index.html`只有五个 view，缺成熟导航、总览、搜索与上下文 | P0 | S0、E01；逐入口不出现 unknown-method |
| U02 | `DESIGN.md`、renderer `styles.css :root`、`AppearanceSettings.tsx` | 另写简化样式，未保留原版语义令牌、阅读设置和深浅主题 | P1 | E02；浅/深、窄屏、焦点、reduced-motion截图对照 |
| U03 | `ConversationView.tsx`、`ChatMessageList.tsx`、`ChatToolCard.tsx`、`ChatActivityStep.tsx` | 文本流为主，缺完整工具输入/结果、diff、思考、耗时、结束归并 | P1 | E03；同一 fixture 比对完整消息项目，不只最终文本 |
| U04 | `ChatComposer.tsx`、`ChatMentionField.tsx`、`ChatImages.tsx`、`ChatQuoteCards.tsx` | 缺完整 @引用、图片/文件/文件夹附件、草稿、排队/插入/中断 | P1 | E04；刷新保留草稿，附件真进入 Agent，超限/失败有反馈 |
| U05 | `ChatRequestCards.tsx`、`ChatDock.tsx`、`ChatPlan.tsx`、`ChatTodos.tsx` | 缺批准/拒绝/问题回答、计划与待办交互，不是状态按钮的替代物 | P0 | E05；拒绝后工具不能执行，允许后只执行一次 |
| U06 | `ConversationInspector.tsx`、`ChatContextMenu.tsx`；分支、分屏、移交、归档 | 缺重命名/置顶/归档/删除/搜索及配置继承、分屏/移交等 | P1 | E06；操作后重启持久，分支上下文不串 |
| U07 | `TaskBoard.tsx`、`TaskDetail.tsx`、`TaskDependencies.tsx`、`TaskInspector.tsx` | 简化看板和 parent_id，不具备完整依赖/详情/验收/重做 | P1 | E07；依赖阻止非法启动，真实改动可审查 |
| U08 | `Squads.tsx`、`SquadWorkPanel.tsx`、`DiscussionView.tsx` | 当前“团队”混合成员顺序回复；缺 squads 工作流与独立 discussions 群聊模型 | P1 | E08；两种对象分别创建/编辑/恢复，成员控制/结果汇总正确 |
| U09 | `UtilityPanelDock.tsx`、`FilesPanel.tsx`、`FileEditor.tsx`、`FileMarkdown.tsx` | 文件面板缺失 | P0 | E09；真实项目读写/未保存提醒/Markdown/SVG/图片预览 |
| U10 | `TerminalPanel.tsx`、`SessionTerminal.tsx`、`PortsPanel.tsx` | PTY终端、会话关联端口面板缺失 | P1 | E10；交互、resize、重连、停止只影响所选会话 |
| U11 | `GitPanel.tsx`、`GitInspector.tsx`、`GitRepository.tsx` | Git/worktree/diff 面板缺失 | P1 | E11；仅临时仓库测试，提交/分支/回退动作有确认 |
| U12 | `ChatPreviewSet.tsx`、`ChatVisualization.tsx`、`FileImage.tsx` | HTML/图片预览、可视化卡片未对齐 | P1 | E12；成品显示、路径越界/脚本隔离/刷新有效 |
| U13 | `SettingsPage.tsx`及其技能/MCP/账号/模型/手机/渠道/插件/存储子页 | 当前单一上游页和Agent列表不能代替设置体系 | P1 | E13；每页保存/取消/失败/重启回读，不留空壳入口 |

### B. RPC / HTTP / 事件契约

| ID | 原版证据/契约 | 当前状态/缺口 | 级别 | 验收 |
|---|---|---|---|---|
| R01 | `protocol/src/rpc.ts` 的 `rpcMethods/rpcNotifications/CORE_FEATURES`；`core/src/rpc-handlers.ts:createRpcHandlers` | Rust protocol 只有 Health/SessionInfo，无方法级 schema、能力协商和参数验证 | P0 | S1、E14；逐项契约兼容，invalidParams/unknown-method准确 |
| R02 | `conversations.*`（rpc.ts:683-971）与 `conversation-service.ts` | 只 list/create + messages append/list；缺 get/configuration/send/respond/continue/watch/stop 等 | P0 | E03～E06、E14；用原前端请求/通知录制回放 |
| R03 | `tasks.*`（628-682）、`protocol/src/task.ts`状态约束、`task-service.ts` | tasks.setStatus 接受任意状态文本，不具备完整状态机和审批约束 | P0 | E07、E14；非法转换被拒，不改数据库 |
| R04 | `squads.*`（435-449）、`discussions.*`（1313-1351） | 创建/列表/顺序回复并不兼容计划、roster、dispatch、control、discussion posts | P1 | E08、E14 |
| R05 | `rpcNotifications`（1515 起）、`conversations.watchChat/chatItems` | 当前 chat.event 直接发当前 socket；缺跨客户端订阅、重放、删除/更改通知 | P0 | E15；双浏览器/断连重连/服务器重启，消息无丢失重复 |
| R06 | `packages/web/gateway.mjs`；`core/src/rpc-server.ts` token/mobile allowlist | `/health`仅返回常量状态；`/session`与RPC未具备等价访问限制 | P0 | E16；未授权/跨站/非信任host拒绝，不泄漏token；合法飞牛入口正常 |
| R07 | `attachments.*`、`previews.*`、`visualizations.read`、`conversation-previews.ts` | 无等价上传、分片/清理、授权预览服务 | P1 | E04、E12、E16 |

### C. 存储、迁移和运行恢复

| ID | 原版证据/符号 | 当前状态/缺口 | 级别 | 验收 |
|---|---|---|---|---|
| D01 | `core/src/task-store.ts`迁移数组；`conversation-store.ts:ConversationStore` | 当前六表不覆盖 stages、消息项目、会话配置/分支/归档/排队 | P0 | E17；复制旧库迁移，逐字段/对象数/附件引用比对，二次迁移幂等 |
| D02 | `task-store.ts` 的 task_repos/task_dependencies；`task-store.ts`、`task-call-store.ts` | tasks只有title/status/agent/parent_id，缺详情/执行配置/仓库/依赖/计划/验收等 | P1 | E07、E17；关联对象保持，坏引用拒绝 |
| D03 | `squad-store.ts`、`discussion-service.ts`、discussion_*表、squad_runs | 缺独立讨论、运行历史、成员设置和状态恢复 | P1 | E08、E17 |
| D04 | `agent-profile-store.ts`、`agent-memory-store.ts`、`mcp-servers.ts`、`model-providers.ts` | 只有settings键值，不能替代这些实体/版本/作用域 | P1 | E13、E18；所有设置重启持久、秘密字段不回显 |
| D05 | `chat-log.ts`、`chat-turn-store.ts`、`agent-run-store.ts`、`usage-events.ts` | 当前messages只有role/text，缺完整工具/运行/用量与审计对象 | P1 | E03、E19；流式中断后可恢复，历史项目完整 |
| D06 | `docs/01-rename-and-migration.md`、现有fpk生命周期 | 当前没有全新安装+原版数据迁移+保留数据升级的完整证据 | P0 | E17、E20；原目录不覆盖，可回滚，不借卸载过关 |

### D. daemon 与系统工作区能力

| ID | 原版证据/符号 | 当前状态/缺口 | 级别 | 验收 |
|---|---|---|---|---|
| W01 | `daemon/src/session-host.ts:createSessionHost`、`output-buffer.ts`、`core/src/daemon-client.ts` | Rust agentd只是pipe子进程封装；缺独立owner、会话目录、重连/恢复 | P0 | E15、E21；关闭网页不杀任务，core重启不误杀，输出补回 |
| W02 | `daemon/src/pty-session.ts`、`core/src/terminal-service.ts`、`terminals.*` | 无PTY/write/resize/attach，不能把一次exec当交互终端 | P1 | E10、E21；交互程序和中文输入正常 |
| W03 | `conversation-files.ts:ConversationFiles/fileScope`、`files.*`、`file-search.ts` | 无项目根与读写授权边界；run_turn_stream设置cwd:None | P0 | E09、E16；路径遍历/软链逃逸拒绝，Agent只在选定项目工作 |
| W04 | `git-service.ts:GitService`、`worktree-service.ts`、`delegation-worktree.ts` | Git status/diff/history/actions/worktree分支隔离缺失 | P1 | E11、E21；脏树不强删，未引用commit保留 |
| W05 | `port-service.ts:PortService`、daemon `session-ports.ts`/`process-lineage.ts` | 无进程归属与监听端口发现/停止 | P1 | E10、E21；不能停止应用外无关进程 |
| W06 | `schedule-service.ts:ScheduleService`、`routine-service.ts:RoutineService`、`cron.ts` | 无持久定时、cron预览、运行记录、错过/时区/禁用处理 | P1 | E22；测试时钟、重启、单次不重复、暂停不执行 |
| W07 | `chat-queue.ts`、`turn-stop.ts`、`agent-calls/task-calls`、`mcp-terminal-tools.ts` | 无完整排队、中断、后台命令生命周期、子Agent委派与交回 | P1 | E05、E21；只停止对应工作，输出不因父回合结束丢失 |

### E. Agent 安装、账号、技能和 MCP

| ID | 原版证据/符号 | 当前状态/缺口 | 级别 | 验收 |
|---|---|---|---|---|
| A01 | `protocol/src/agents/index.ts`与各descriptor；`core/src/agents/` adapters；`system.environment/agentCliStatus` | 当前10项目录、6种one-shot profile；descriptor与能力协商不完整 | P0 | S2、E18；逐Agent能力矩阵，检测≠安装≠登录≠可聊天 |
| A02 | `agent-cli-installation.ts:AgentCliInstaller`、`agent-cli-maintenance.ts`、`agent-cli-download-service.ts` | 已有npm安装/卸载、运行时bootstrap/日志；升级/取消/下载安装等未对齐 | P1 | E18；真实安装/升级/失败恢复/卸载，前后版本与数据核对 |
| A03 | `core/src/agents/*` 会话adapter；`conversations.continue` | 4个ACP-only未接通，其余启动profile尚非完整会话；无持久resume | P0 | E03、E18；至少两轮记住随机口令、工具/权限/退出/重连逐项测 |
| A04 | `accounts.*`、`agent-accounts.ts:AgentAccountStore`、`AgentAccountSettings.tsx` | 无登录就绪/账号切换/登录反馈；NAS实测Claude返回Not logged in | P0 | E18；登录和未登录分别验证，不读取/改写其他应用私人配置 |
| A05 | `agent-profile-service.ts`、`agent-memory-service.ts`、`AgentProfileEditor.tsx` | 无保存的智能体身份、头像、配置、协作权限和记忆审核 | P1 | E18；创建/更新/归档/删除阻塞、记忆接受/拒绝有持久记录 |
| A06 | `mcp-main.ts`、`mcp-server.ts`、`mcp-agent-tools.ts`、`mcp-servers.ts`、`mcpServers.*` | 无内置工具服务和第三方MCP配置/探测/注入；不能用CLI自身工具替代 | P1 | E18；每Agent调用同一无害测试MCP，返回工具结果/断连错误可见 |
| A07 | `skills-library.ts:SkillsLibrary`、`skills.*`、`SkillsSettingsSection.tsx` | 无技能发现/安装/激活/更新/回滚/本地技能管理 | P1 | E18；仅fixture技能目录，不联网发布，作用域和回滚核对 |

### F. 模型、服务商、用量与代理

| ID | 原版证据/符号 | 当前状态/缺口 | 级别 | 验收 |
|---|---|---|---|---|
| M01 | `model-providers.ts:ModelProviderStore`、`model-provider-models.ts`、`ModelProviderSettings.tsx` | 单一baseUrl/key，不具备多provider实体、模型列表/头/探针/绑定 | P0 | E19；两个provider分别保存和绑定，互不覆盖 |
| M02 | `protocol/src/model-provider.ts`、各descriptor modelProviders、`provider-launch.ts` | 四上游协议Anthropic/Responses/Chat/Gemini未对齐；proxy明确501分支 | P0 | S3、E19；协议×Agent×流式/非流式矩阵，含工具调用/错误/取消 |
| M03 | `conversations.setModelProvider/setAccount/setOption`、handoff-provider | 只做单一热切换上游，缺每会话/Agent/团队成员绑定与原生账号并存 | P0 | E18、E19；同机并发两会话各自上游，不能串key/model |
| M04 | `usage-service.ts`、`usage-analytics.ts`、`model-metering.ts`、`quota-alert.ts` | 用量、额度、费用、统计/耗尽恢复缺失 | P1 | E19；fixture账本确定性计算，真机用量不伪造 |
| M05 | `agent-proxy.ts:AgentProxyService`、`AgentProxySettings.tsx` | 模型协议代理不等同网络代理设置/测试；尚无完整代理策略 | P1 | E19；命令级代理，不动系统代理，不向免费代理传密钥 |
| M06 | `docs/03-magpie-integration.md` | 用户明确后置 | P2 后置 | 后置事项单独记录，不阻碍非magpie功能完成 |

### G. 周边与扩展

| ID | 原版证据/符号 | 当前状态/缺口 | 级别 | 验收 |
|---|---|---|---|---|
| X01 | `mobile-service.ts`、`bridge-admission.ts`、`bridge-pass.ts`、`mobile.beginPairing/confirmPairing/revoke` | 手机配对、设备凭据、权限allowlist、中转缺失 | P1 | E23；真实手机配对/重连/吊销/离线，未知方法不越权 |
| X02 | `channel-service.ts`、`channel-gateway-main.ts`、`channel-slack.ts/channel-feishu.ts/channel-dingtalk.ts` | Slack/飞书/钉钉配置、连接、消息归属/任务回报缺失 | P1 | E24；每平台独立凭据/签名/重试/幂等；mock与真实回包分列 |
| X03 | `obsidian-vaults.ts:readObsidianVaults/inspectKnowledgeFolder`、`knowledge.vaults/inspect`、`KnowledgeBaseSettings.tsx` | 知识库发现、目录检查和绑定缺失；原版不是承诺向量数据库/RAG | P1 | E25；临时Markdown库只读检查，选目录授权，不改别的软件配置 |
| X04 | `plugin-service.ts:PluginService`、`plugin-package.ts`、`PluginPageView.tsx`、`plugins.pageFiles/pageCall` | 插件安装/启停/更新/回滚和自绘页缺失；原Web未展示的自绘页仍是用户约定补齐项 | P1 | E26；fixture插件安装/自绘页/调用权限/卸载，异常不拖垮core |
| X05 | `BrowserNotificationSettings.tsx`、`conversation-alerts.ts`、`task-review`通知 | 通知授权/设置/任务待验收/失败反馈未对齐 | P1 | E27；前台/后台/拒绝授权/HTTPS与局域网限制正确提示 |
| X06 | `SourceInboxView.tsx`、`source-service.ts`、`sources.*` | 收件箱、来源导入/调查/评论/写回缺失；此前全量UI包含这一路径，不能无声删除 | P2 核准范围 | E28；先只读fixture；对外评论/写回须单独授权 |
| X07 | `pull-request-service.ts`、`pullRequests.*`、`coding-rule-service.ts`、`session-imports.ts` | PR、规则、历史会话导入等扩展面未对齐 | P2 核准范围 | E28；临时repo/副本，只读优先，发布PR另行授权 |
| X08 | `workbuddy-images/video/plugins`、弹幕/远程微信等descriptor扩展 | 原版存在，但当前承诺粒度不明确，不写“已支持”也不擅自忽略 | P2 核准范围 | S1导出的完整方法清单逐组签收 |

## 5. 可执行检查命令与实际验收操作

### S0：定位与原版前端构建（隔离，不碰NAS）

```bash
export ORIGINAL=../antumi-reference
export AGKER=./
# 原版前端确实共用renderer；只读检查
rg -n 'desktop/src/renderer|OverviewView|RoutinesView|UtilityPanelDock|SettingsPage' \
  "$ORIGINAL/packages/web/src/entry.tsx" "$ORIGINAL/packages/desktop/src/renderer/src/App.tsx"
# 原版构建验证；不会改写真实ANTUMI_HOME
(cd "$ORIGINAL" && pnpm --filter @antumi/web build)
# Rust当前回归；通过≠全量产品通过
(cd "$AGKER" && cargo test --workspace && cargo build --release)
```

### S1：准确提取完整协议清单及行号（只读、可复跑）

```bash
python3 -I - <<'PY'
from pathlib import Path
import re
from collections import Counter
root = Path('${WORKSPACE}')
p = root / 'antumi-fork/packages/protocol/src/rpc.ts'
mode = None
requests, notifications = [], []
for n, line in enumerate(p.read_text().splitlines(), 1):
    if line.startswith('export const rpcMethods = {'): mode = 'request'
    if line.startswith('export const rpcNotifications = {'): mode = 'notification'
    if line.startswith('export type RpcMethod'): mode = None
    m = re.match(r"  '([^']+)':", line)
    if m and mode:
        (requests if mode == 'request' else notifications).append((m[1], n))
for label, rows in [('request', requests), ('notification', notifications)]:
    print(label, len(rows), dict(sorted(Counter(k.split('.')[0] for k, _ in rows).items())))
    for name, n in rows: print(f'{label}\t{name}\t{p}:{n}')
p = root / 'agker/crates/agker-web/src/main.rs'
s = p.read_text()
methods = sorted(set(re.findall(r'if method == "([^"]+)"', s) +
                     re.findall(r'^\s*"([\w.]+)" =>', s, re.M)))
print('Rust explicit dispatcher methods:', len(methods), methods)
print('NOTE: method-name intersection is NOT contract compatibility or feature coverage.')
PY
```

### S2 / S3：核对未实现分支，避免“安装即接入”“三协议全部支持”

```bash
rg -n 'ACP|unsupported|None|profile_for' "$AGKER/crates/agker-agents/src/launch.rs"
rg -n 'not_implemented|streaming for|anthropic upstream' "$AGKER/crates/agker-proxy/src/routes.rs"
rg -n 'cwd:|resume|session|history' "$AGKER/crates/agker-web/src/main.rs" \
  "$AGKER/crates/agker-agents/src/launch.rs"
```

### E01～E28：行为验收清单（必须落可复现测试，不允许空占位测试）

这些是测试设计和实际操作指令，**不是当前已有/已经跑过的测试命令**。实现者应提供对应自动化脚本/测试名；测试缺失时状态仍然“未验收”。测试home、项目、仓库均用新建隔离目录；不得对真实用户目录执行写入测试。

| 编号 | 执行操作与断言 |
|---|---|
| E01 | 在相同1280×800/1920×1080视口分别打开原版与Agker；按导航逐页打开，录下截图、浏览器错误和RPC错误。每个保留入口必须可操作而非仅渲染标题。 |
| E02 | 浅色/深色各一轮；390×844与768宽度；Tab/Shift+Tab/Enter/Escape；系统减少动态。无截断、遮挡、焦点丢失。视觉按原版信息结构与语义令牌对照。 |
| E03 | 两轮随机口令会话；一次工具调用、一次失败、一次取消、重连后继续。真实Agent和真实上游回复分别存证，工具输入/输出/耗时/结果齐全，第二轮确实读取第一轮上下文。 |
| E04 | 文本、图片、单文件、嵌套文件夹、@引用、粘贴；刷新草稿；超限/断网上传/重复提交；核对Agent实际收到的数据及附件生命周期。 |
| E05 | 无害但需要批准的fixture工具：先拒绝确认未执行；再允许确认仅执行一次；回答问题/更改答案/取消；客户端断连不能被默认为批准。 |
| E06 | 会话重命名、置顶、归档/恢复、搜索、配置继承、分支、移交、分屏；重启后核对；删除测试对象须确认且不连带删其他对象。 |
| E07 | 创建含详情、依赖、项目、执行者的任务→计划/审批→执行→查看diff→验收；再测失败/重做/取消/非法状态转换；真实工作产物存在而非只改status。 |
| E08 | 独立验证团队(squad)规划/分配/控制/交回与讨论(discussion)成员/话题/轮次/历史；中途暂停恢复，成员失败不伪装全队成功。 |
| E09 | 临时项目文件树、搜索、打开、修改、保存、脏内容保护；Markdown/SVG/图片预览；Agent执行cwd与用户选择一致。 |
| E10 | PTY交互程序、中文输入、窗口resize、断连重连、关闭终端；列监听端口，停止受管测试进程，无关进程仍活着。 |
| E11 | 新建临时Git仓库，制造新增/修改/删除/重命名；对照git status/diff/log；分支与worktree互不污染；脏树/未引用commit不强删；不push到真实远端。 |
| E12 | Agent产出HTML、两张图片与文本；预览组/切换/放大/刷新；伪造越界路径和恶意HTML只在隔离fixture测，不能读宿主秘密或获取RPC凭据。 |
| E13 | 每个设置页更改→取消/保存→刷新/重启；未保存状态准确；错误回显；秘密字段只掩码；停用功能没有常驻连接/轮询。 |
| E14 | 以原版schema序列化请求，对Rust响应/通知逐项校验；缺参、错类型、超长、未知方法、重复ID与重试；错误码准确、无空成功。 |
| E15 | 两客户端订阅同一会话、运行期间关一页再开、网络断开再连；运行输出序列与持久历史对账，无丢失/重复；其他RPC在运行中仍可响应。 |
| E16 | 未登录/错误token/Origin/Host访问与合法飞牛入口；文件相对路径/绝对路径/软链/跨项目；全部只读探针先行；敏感信息不进入日志。 |
| E17 | 先备份并复制原版及当前Agker数据到测试home；迁移/重复迁移/中途失败/回滚；逐项核对记录、附件、配置和引用，不打开真实库做迁移试验。 |
| E18 | 按Agent逐行填：发现→安装→版本→登录→两轮对话→工具→权限→MCP→技能→第三方模型→升级→卸载。每格标自动化/模拟/真机/阻塞；不能共享一个“通过”。 |
| E19 | 四协议×流式/非流式×工具×错误/取消；两provider并发隔离、真实服务商各测；账本/额度确定性fixture与真实用量分列；断网/429/401/无效SSE有明确错误。 |
| E20 | 新包内容/校验和/版本核对→隔离安装→保留数据升级→停止/启动→桌面入口和内网入口→回滚。记录安装前后数据清单；无需卸载，不向公开网络开端口。 |
| E21 | 浏览器关闭、core重启、daemon退出、Agent子进程退出/后台任务超时四类分别测；核对所有权、回收、日志和恢复，不杀应用外进程。 |
| E22 | 注入测试时钟验证单次/cron、时区、夏令时/月底、重启、暂停/恢复、错过时间；任务仅执行一次、历史可查，不真的等待数天。 |
| E23 | 真手机配对/同意/断连/重连/吊销；可达网段内测；吊销后旧凭据失效，手机不可调用非allowlist管理方法，中转状态准确。 |
| E24 | Slack/飞书/钉钉各自mock签名、重复事件、连接失败、任务报告；真实连接仅在用户提供对应配置后验收，不发送未授权消息。 |
| E25 | 临时Obsidian/Markdown目录发现、检查、配置/Agent绑定；越界/符号链接/权限失败；只读其他软件格式，不替用户写其配置。 |
| E26 | 本地fixture插件安装、版本、启停、升级/回滚、页面静态资源和pageCall；调用越权拒绝；故障隔离；卸载只清该插件所属测试数据。 |
| E27 | 浏览器通知允许/拒绝、不支持环境、前台/后台、成功/失败/待验收；没有通知权限也能从页面读到状态，不伪造“已通知”。 |
| E28 | 来源、PR、规则、导入及扩展方法逐组列原版证据和范围决定；保留项必须fixture+UI+真实条件验收；公开发布/评论/写回不在内部验收中自动执行。 |

## 6. 完成判定与证据记录格式

每条功能必须记录：

```
ID / 原版页面+源码符号 / Rust契约+实现路径 / 前端路径
自动化：命令、退出码、测试名、断言
模拟：fixture版本、请求/通知和产物（不含秘密）
真机：包版本+SHA256、设备、浏览器/视口、操作、实际结果
异常：断线/取消/重启/权限/空结果等
数据：安装/升级/迁移前后核对、回滚记录
状态：缺失 | 部分 | 代码存在/未验收 | 模拟通过 | 真机通过 | 明确后置/排除
```

- 测试数、包大小、`/health`、页面截图、`--version`均不能单独判功能通过。
- 对没有真实凭据/设备的项目，记录“阻塞”及阻塞点，不编造成功、不降低验收标准。
- 全量交付前，P0+P1的每项必须通过，并公布P2的明确范围决定及所有仍未完成项；不存在用隐藏入口或“后续再补”完成全量的口径。
- 本次文档核查没有执行安装、卸载、数据库迁移、对外消息或源代码修改。历史报告中的部分测试结果只能作为历史线索，不升级为本轮验证结果。

## 7. 2026-12-12 首批进展（仍不构成全量验收）

本轮按“先复用原版信息结构、再让 Rust 承接能力”推进，已完成并测试了下面这些**代码级**能力。它们的状态是“代码存在 + 自动化通过”，不是“原版全量对齐”或“NAS 真机通过”。

### 已落地（可直接核对代码与测试）

| 能力 | 实现 | 验证 |
| --- | --- | --- |
| 工作区 RPC：项目登记/列表/遗忘、文件目录/读取/创建/保存（revision 冲突）、只读 Git、Linux 监听端口、显式 argv 后台命令 | `agker-web/src/workspace.rs`、`agker-store/src/projects.rs`、`agker-agentd/src/commands.rs` | `cargo test --workspace` 全部通过；隔离 HTTP/WS 冒烟 |
| 会话项目绑定（用于回合 cwd） | `agker-store/src/conversation_config.rs`、`conversations.configuration/setProject`、`run_turn_stream` 经 `workspace::project_path` 解析 | 单测：绑定/解绑/坏引用/被引用项目拒绝遗忘；RPC 端到端手测 |
| 安全边界（基础单用户） | 新 RPC 要求 `params.token`；`/session` 与 `/rpc` 拒绝跨站 Origin；`/session` `no-store`；命令默认关闭（`AGKER_ALLOW_COMMANDS=1` + `confirm:true`，非沙箱） | `workspace_requires_session_token_before_any_io`、`browser_origins_must_match_host_exactly` |
| 模型协议选择与原生透传 | `provider.kind`（openai_chat / openai_responses / anthropic）；原生 Messages/Responses 转发；Settings 原子保存 | `provider_settings_validate_kind_preserve_secret_and_do_not_echo_it`；proxy 集成测试 |
| 增量流式转码 | `agker-proxy/src/stream.rs`：跨块 UTF-8、CRLF、多 data 行、[DONE]；Messages/Responses 首块即发、工具参数分片 | proxy 库 6 + 集成 17；含首包 <500ms 断言 |
| Agent 能力声明 | `agker_agents::capabilities(id)`：安装/检测/对话/第三方适配分开；DSH/MCode/ZCode 无依据命令已撤 | `cargo test -p agker-agents` 28 |
| 前端 | 新增「工作区」页（文件编辑/只读 Git/端口/后台命令）、模型协议选择、Agent 能力徽章、会话搜索/Markdown 导出、工具事件、Markdown/代码块渲染（vendored marked + DOMPurify） | 浏览器 mock 与隔离实例手测；`agker-web` 测试通过 |

### 仍未完成（不得标全量）

- PTY 交互终端、终端 resize/重连、完整 Git 写操作与 worktree、定时/例程、审批/分支/计划状态机、附件与预览、MCP/技能库、账号登录、手机配对、渠道、知识库、插件与自绘页、用量/额度。
- 七个 Agent 的会话 driver（OpenCode/Kimi/CodeBuddy/Pi/DSH/MCode/ZCode）仍未移植；其中 Pi 是 RPC、DSH 是专用 profile、MCode 是 ACP、ZCode 是 app-server，不能拿猜测的 one-shot 命令替代。
- Chat→Anthropic 仍不保留 thinking/cache；Chat→Responses 未映射内置工具/图片/reasoning；这些组合未做真实供应商验收。
- 文件路径仍缺 openat2 级并发 symlink race 防护；`/session` token 不是设备鉴权；命令不是沙箱。
- NAS 安装、升级保数据、数据迁移、真实供应商/真实 CLI 回合均未在本轮执行。

### 2026-12-12 部署记录（0.1.7-3）

- 自动化：`cargo test --workspace` 73 通过（agentd 5 / agents 28 / proxy 6+17 / store 10 / web 7）。
- 隔离测试 NAS：`0.1.7-3` 运行中；升级前 `/vol1/@appdata/agker` 已备份为 `<NAS_PRIVATE_UPLOAD_DIR>/agker-data-backup-1797062593.tar.gz`；升级后 5 条旧会话与已登记项目均保留。
- 浏览器手测：工作区页登记 Demo → 列表/读取 `README.md` → 会话绑定 Demo（提示「会话已绑定项目」）→ 模型页协议选择与 Agent 能力徽章可见。
- 工作区根默认 `$AGKER_HOME/workspaces`（FPK 中 `AGKER_HOME` 本身已是数据目录），额外根需 `AGKER_WORKSPACE_ROOTS`；命令默认禁用。
- 仍未执行：真实供应商/真实 Agent 回合（NAS 上 Claude Code 仍未登录）、数据迁移、PTY、审批、渠道等 P0/P1 剩余项。

### 2026-12-12 持续会话与任务状态机（0.1.8 候选）

- R02/R05、D01、W01：新增网关持有运行、持久化有序事件、游标重播、请求幂等、单活动回合及数据目录独占锁。仅网页断连不终止运行；服务重启标记中断，不声称具备独立 daemon 子进程重接管。
- R03：新增不可绕过的审批/依赖/验收状态机、冻结的批准快照、尝试 ID 与旧回调防护，详情抽屉提供对应交互。
- A03：Claude/Codex 显式原生会话 ID 恢复已通过模拟 CLI；缺原生 ID 时拒绝假续聊。其他 Agent 与真实供应商回合仍待验证。
- 自动化：105 项 Rust 测试及 strict Clippy 通过；浏览器模拟事件/Markdown 回归、隔离任务 RPC 和任务抽屉实点另见 `10-persistent-sessions-task-workflow.md`。独立审查发现的重启后任务卡死已修复，最终 FPK 解包程序通过强制中断、幂等恢复与重新审批验收回归。
- 云 NAS：候选包已上传 `<NAS_PRIVATE_UPLOAD_DIR>/agker-0.1.8-1-x86.fpk` 并复核大小，尚未升级：既有 SSH 认证失败，旧 0.1.7-3 保持运行。构建、上传、安装、真实供应商验收分开记，不互相代替。

### 2026-12-12 前端、后端和框架复核（0.1.9-2 候选）

| 基线项 | 本轮状态及证据 | 仍缺 |
|---|---|---|
| U01/U02/U03/U04/U06/U07/U09/U13 | [UI 对比](11-ui-parity-remediation.md)：重整导航／上下文／主内容与检查抽屉；三配色、浅深、密度、字号；搜索、改名、归档、删除、正文补播和安全 Markdown 预览；真浏览器在 mock 中 55 条断言、解包网关 10 组及任务闭环通过。 | 总览、附件、会话分支、真实工具审批、完整检查器与设置体系；只做了代表性文字对比度检查，非完整可访问性审计。 |
| R01/R02/D01/D04 | [后端对比](12-backend-parity-remediation.md)：六个新方法，SQLite 外观设定、会话生命周期、FTS5 标题和正文索引；构造旧库迁移与重开通过。原版 508 请求、71 通知，Agker 60 个静态分派候选，不作完成率。 | 完整类型化契约、能力协商、多客户端变更通知、原 Antumi 业务数据迁移、真实大库升级。 |
| W01/W02/W05/D06 | [框架对比](13-framework-parity-remediation.md)：本地有界 Supervisor 库、隔离打包、资源版本戳、停机后数据库备份、端口保留、过期 PID 校验；本地生命周期脚本测试通过。 | Supervisor 未接网关；没有独立 daemon、PTY 重连或端口归属闭环。真实 NAS 应用中心升级及回滚仍未验证。 |

集成证据：`scripts/verify.sh` 全仓通过（149 项 Rust 测试、strict Clippy、格式、JS 语法、包校验负例）；解包后二进制与本次 release 构建一致，浏览器、HTTP/WS 契约、强制重启及生命周期脚本均通过。包为 `deliver/agker-0.1.9-2-x86.fpk`（工作区上一级），5,139,671 字节，SHA-256 `4996b9fd250d289c01fdb294ec18660295bbe76978e3ed40009f4998d0495719`。仅本地未签名候选，本轮未上传或安装；Agent 运行用夹具，不是供应商验收。其余差距继续按表验收，不能从本批通过推导全量对齐。

### 2026-12-13 协作、外观和手机增量（最终集成中）

| 基线项 | 已实施与证据 | 仍缺/边界 |
|---|---|---|
| U08/R03 | 新持久化顺序协作链：每步独立职责/指令/会话，传递前序有界输出、失败阻断、取消后继、人工验收；真实Chromium+Rust+SQLite+CLI夹具16组通过；store/runtime独立复验见docs/23。 | 非通用DAG、并行worktree、自动接管进程、工具审批、独立discussions群聊；角色名称不隔离工作区权限。 |
| U01/U02/U13 | 五配色与预览/预设，对比度/减少动效/消息宽度/圆角；Rust持久化并实测重启回读；手机导航与键盘可见区适配。 | 非完整设置体系或完整WCAG；真实手机/Safari待验。最终完整源/包门禁尚未通过，不能把单项通过记作最终交付。 |
| M03 | 多服务商/模型发现/按Agent绑定及隔离执行已在0.1.9批次实施，docs/17/19给出103项实际网关夹具路由证据；本批发现异步保存刷新丢未保存路由草稿，正在修复。 | 真实供应商、逐会话独立覆盖、完整原生账号与协议仍需验收/实施；未解决的草稿缺陷阻断新候选发布。 |
| X01 | docs/21已复核T3/Orca/Antumi手机及CF方案，实际只完善响应式Web。 | 设备配对/权限/吊销、推送、离线队列、CF中转均未实现或部署；/session不是设备认证，未公开入口。 |

2026-12-13只读确认NAS为running/0.1.9-5/4790；安装执行与保数据过程未由本批见证，不能倒推旧记录为已验收。新增协作/外观/手机尚未部署。后续最终包、门禁与限制统一在docs/23记录；本表不宣布全量对齐。
