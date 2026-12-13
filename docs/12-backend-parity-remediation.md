> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 后端对齐整改：设置、会话管理与搜索（第一批）

> 状态口径：本文只记录**本轮代码级实现与本地自动化验证**。真实 NAS 升级、真实供应商/真实 Agent 回合、附件、消息分支、用量计费等仍未完成，不得据此宣称全量对齐。基线见 `07-full-parity-baseline.md`，持续会话契约见 `10-persistent-sessions-task-workflow.md`。

## 1. 本批交付范围

新增 6 个 RPC（前端 `dist/lib/appearance.js`、`dist/lib/conversation-list.js` 已按此契约调用）：

| 方法 | 参数 | 返回 | 主要错误码 |
|---|---|---|---|
| `settings.get` | `token` | `{settings:{palette,mode,density,fontScale}}` | `-32010` |
| `settings.set` | `token`、`settings`（部分字段） | `{settings:完整对象}` | `-32602`、`-32010`、`-32000` |
| `conversations.rename` | `token`、`id`、`title` | `{conversation}` | `-32602`、`-32001`、`-32010` |
| `conversations.archive` | `token`、`id`、`archived` | `{conversation}` | `-32602`、`-32001`、`-32010` |
| `conversations.delete` | `token`、`id`、`confirm:true` | `{ok:true}` | `-32602`、`-32001`（仅聊天历史查询）、`-32009`、`-32010` |
| `conversations.search` | `token`、`query`、`limit?` | `{results:[{id,title,agent,updated_at,snippet,archived}]}` | `-32602`、`-32010` |

错误码统一沿用现有约定：`-32010` 会话 token 缺失/错误，`-32602` 参数非法，`-32001` 资源不存在，`-32009` 资源忙（运行中冲突），`-32000` 存储操作失败（不返回 SQL、路径或密钥）。参数错误一律返回稳定 code + 人类可读 message（英文，避免编码歧义）。

## 2. 实现位置与行为

### 2.1 设置（`crates/agker-store/src/backend.rs`）

- 默认值 `terracotta / system / comfortable / 1.0`；仅在首次写入后落库，`settings.get` 对未写入的库返回默认值而不产生写事务。
- 持久化为 `settings(key='ui.appearance', value=JSON)`，与其他 `provider.*` 设置共用表，重启后读取同一行。
- 合法值：
  - `palette`：`terracotta|indigo|nord|paper|catppuccin`
  - `mode`：`system|light|dark`
  - `density`：`comfortable|compact`
  - `fontScale`：有限数且 `0.85..=1.3`
- 部分更新只改传入键；未知键、非对象 payload、`null`/字符串/越界数值整体拒绝，不产生部分写入。
- 写入使用 `TransactionBehavior::Immediate`，两个并发部分更新不会互相覆盖键。
- 已存 JSON 损坏时 `settings.get` 返回 `-32000`，不静默回退默认值（避免把损坏数据当成用户选择）。
- 客户端不能传 actor/时间戳；本方法没有这类字段。

### 2.2 重命名 / 归档（`backend.rs`）

- 重命名：`trim` 后 1–200 个 Unicode 字符；拒绝纯空白、控制字符、超长；标题未变化时不写库、不推进 `updated_at`（幂等）。
- 归档：新增 `conversations.archived INTEGER NOT NULL DEFAULT 0 CHECK(archived IN (0,1))`。`Conversation` 新增 `archived: bool` 字段。
- **向后兼容决定**：`conversations.list` 仍返回全部会话（含归档），只是多了 `archived` 字段；默认列表是否隐藏归档由现有 UI 过滤。没有改变老客户端“列表返回全部”的行为，因此不构成破坏性变更。
- 归档接口命名为 `conversations.archive`（本批契约），不对应原版 `conversations.setArchived`；原版命名差异在迁移时由适配层处理。

### 2.3 删除（`backend.rs`）

- 必须 `confirm:true`，否则 `-32602`。
- 事务内先做忙碌检查：该会话有 `chat_runs.status='running'`，或 `task_details.conversation_id` 指向的任务处于 `running` → `-32009`，不删除任何行。
- 任务不随会话删除：事务内把 `task_details.conversation_id` 置空（保留任务及其 append-only `task_events` 历史，历史事件中的旧会话 ID 作为审计快照保留）。
- 随后删除 `conversations`；`messages`、`chat_runs`、`chat_events`、`chat_sessions`、`conversation_configuration`、`search_documents` 由外键 `ON DELETE CASCADE` 清理，`search_documents` 的 FTS 触发器同步移除倒排项。
- **重复删除语义：幂等返回 `{ok:true}`**（不返回 `not_found`）。不存在的 ID 与已删除 ID 行为一致，便于前端重试。
- 删除后 `conversations.list` 不再出现；`conversations.history` 返回 `-32001`（会话不存在）；搜索不再命中该会话任何消息。

### 2.4 搜索（`crates/agker-store/src/search.rs`）

- 使用 bundled SQLite 的 **FTS5**（`libsqlite3-sys` 编译参数已含 `-DSQLITE_ENABLE_FTS5`）。
- `search_documents(id, conversation_id, source, original, normalized, terms)` 保存原文与折叠后的文本；`conversation_search` 为 FTS5 external-content 表（`content='search_documents'`）。
- `terms` 是 Unicode 字符的 1/2/3-gram 编码（`g<hex>x...`），因此 1–2 字符查询与中文查询同样走索引，不退化为 `%LIKE%` 全表扫描。
- 写入路径统一：
  - `create_conversation` 索引标题；
  - `insert_message`（`messages.append`、`chat_begin` 用户消息、`chat_finish` 助手消息共用）索引正文；
  - `rename_conversation` 重新索引标题。
- 查询：先用 `conversation_search MATCH ?` 缩小候选，再对候选行做 `instr(normalized, query)` 精确子串确认，按会话去重后 `ORDER BY updated_at DESC, id LIMIT ?`；原文只对最终上限内的行读取。**没有 N+1 查询，也没有无限制全表扫描**。
- `EXPLAIN QUERY PLAN` 回归测试断言计划包含 `conversation_search` 且不对 `search_documents` 做无索引全扫。
- 大小写不敏感通过 `normalized = text.to_lowercase()` + 查询同样折叠实现；snippet 在原文附近截取 ≤160 字符，换行折叠为空格，JSON 序列化负责转义。
- `query.trim()` 为空返回 `[]`；超过 200 字符或含控制字符返回 `-32602`。
- `limit` 默认 20，上限 50。**兼容决定**：现有前端发送 `limit:100`，服务端按 50 截断而不是报错，避免已发布 UI 搜索直接失败；契约仍声明“最多返回 50 条”。
- 索引在旧库首次升级时一次性回填（标题 + 全部消息），之后由写入路径增量维护；二次启动不重复回填。

### 2.5 方法名常量（`crates/agker-protocol/src/methods.rs`）

新增 `methods::{SETTINGS_GET,SETTINGS_SET,CONVERSATIONS_RENAME,CONVERSATIONS_ARCHIVE,CONVERSATIONS_DELETE,CONVERSATIONS_SEARCH}`，本批新方法在分派器中全部引用常量。旧方法暂保留字符串字面量。

迁移方式（不强制本轮全改）：

1. 在 `agker-protocol/src/methods.rs` 增加 `pub const X: &str = "domain.action";`。
2. 分派位置把 `"domain.action"` 替换为 `methods::X`。
3. 每迁移一组补一条同名 RPC 回归测试；全部迁移完成后再考虑用 `match` 常量替代自由字符串，避免一次性大改引入行为差异。

## 3. 数据库迁移

`Store::open` 顺序（`crates/agker-store/src/lib.rs`）：

1. 执行 `MIGRATIONS`（`CREATE TABLE IF NOT EXISTS`，新库直接带 `archived`）。
2. `ensure_column(messages, agent)`、`ensure_column(tasks, parent_id)`（沿用旧逻辑）。
3. `task_workflow::migrate`。
4. 一个 `IMMEDIATE` 事务内：`conversation::migrate` → `ensure_column(conversations, archived, ...)` → `search::migrate`。

`ensure_column` 通过 `PRAGMA table_info` 判断列是否存在，旧库只执行 `ALTER TABLE ADD COLUMN`，不改写既有行；新列带 `DEFAULT 0`，因此 0.1.8 候选结构的用户库直接启动即可升级。搜索表/索引/触发器均为 `IF NOT EXISTS`，回填仅在 `search_documents` 首次创建时执行。迁移整体在事务内，失败不会留下“列已加、索引未建”的半成品。

升级测试 `backend::tests::legacy_database_upgrade_preserves_rows_and_is_idempotent`：手工构造旧结构（无 `archived`、无搜索表）→ 打开两次 → 断言旧会话/消息/任务保留、默认 `archived=false`、标题与正文可搜索、改名/归档生效、二次打开幂等。

**限制**：本轮没有在真实 NAS 的 0.1.8 用户库副本上执行迁移，只做了构造旧结构的自动化升级测试。真实库升级仍需按 `07` 的 E17 在备份副本上验收。

## 4. 安全边界

- 6 个新方法全部要求 `params.token == /session` token，未授权返回 `-32010`；测试逐一断言。
- 复用既有 `same_origin`：`/session` 与 `/rpc` 仍拒绝与 Host 不一致的 Origin；本批未放宽任何 Origin/token 规则。
- 服务端生成时间戳（`now()`），不接受客户端 actor/时间；删除忙碌检查在事务内完成，避免“检查后被 `chat_begin` 抢占”的窗口。
- 错误信息不包含 SQL、文件路径、token 或供应商密钥。

## 5. 测试与验证

### 5.1 Rust

```bash
PATH=${RUST_TOOLCHAIN_BIN}:$PATH \
CARGO_HOME=${CARGO_HOME} \
cargo test --workspace
```

本轮实测：**149 passed, 0 failed, 0 ignored**（agentd 17 / agents 37 / proxy 6+17 / store 60 / web 12；其余 doc-tests 0）。新增覆盖：

- 设置：默认值、部分合并、非法值/未知键/非对象、重开持久化、损坏 JSON、边界 `0.85/1.3`；
- 重命名：trim、空白/控制字符/201 字符拒绝、不存在、幂等、8 线程文件库并发；
- 归档：切换、列表字段、重复调用不推进时间、不存在；
- 删除：必须 confirm、幂等、级联消息/运行/事件/搜索、运行中聊天拒绝、运行中任务拒绝、完成后解除任务引用且保留任务；
- 搜索：标题/正文/大小写/中文/单字符/FTS 元字符、去重、排序与上限、空白查询、超长/控制字符拒绝、删除后不残留、直接删消息后不残留、`EXPLAIN QUERY PLAN` 走 FTS；
- 升级：旧结构两轮打开保数据。

```bash
cargo clippy --workspace --all-targets -- -D warnings   # 通过，无诊断
cargo fmt -p agker-store -p agker-web                    # 已执行
```

专项阶段只格式化写入范围内的 `agker-store` 与 `agker-web`；当时全仓 rustfmt 仍有遗留差异。随后主线统一了 `agker-agents`/`agker-proxy` 格式，框架代理整理了 `agker-agentd`；2026-12-12 主线执行 `scripts/verify.sh`，全仓 fmt、strict Clippy、149 项 Rust 测试、前端语法和包校验负例全部通过（exit 0）。格式修改不代表新增能力。

### 5.2 HTTP/WS 契约测试

```bash
cargo build -p agker-web
node tests/api-settings-conversations.mjs
```

脚本自建临时 `AGKER_HOME`、只绑定 `127.0.0.1`、随机高位端口，结束删除临时目录；可通过 `AGKER_BIN` 指向其他构建产物。覆盖：6 方法匿名拒绝、设置默认/部分更新/7 类非法值/重启保留、重命名 trim+幂等+非法/不存在、归档与 list 字段、搜索大小写/空白/limit 截断 50、删除必须 confirm/级联/历史 404/重复删除、两次重启后设置与归档保留。本轮实测输出 `api-settings-conversations: PASS`。

已验证：上述命令在本机离线构建环境通过。
未验证：NAS 0.1.8 真实库升级、真实 Agent 运行中删除拒绝的端到端 UI 操作、真实浏览器手动回归、多客户端并发删除。

## 6. 本批**没有**实现

- 附件上传/读取/清理（`attachments.*`）、预览授权（`previews.*`）；
- 消息编辑、重试、分支/fork/rewind、阶段与 chat item 分页；
- 用量统计、计费、额度与自动化（`usage.*`）；
- 多账号/Agent 登录（`accounts.*`）、MCP、技能库、定时/例程、渠道、手机配对；
- 会话置顶、搜索文件、模型绑定、审批请求响应（`conversations.respond`）、中断/停止；
- 原版方法名兼容别名（如 `conversations.setArchived` 未提供）。

## 7. 对照 antumi 的缺失盘点（按 UI 价值排序）

证据均在只读的 `antumi-fork/packages` 下；行号来自 `protocol/src/rpc.ts`（2026-12 快照）。

| 优先级 | 缺失能力 | 原版方法/证据 | Agker 现状 |
|---|---|---|---|
| 1 | 会话详情与完整消息流 | `conversations.get`（683-694）、`conversations.messages`（940）、`conversations.chatItems`（934）；`core/src/conversation-service.ts`、`conversation-store.ts`、`chat-log.ts` | 只有 `messages.list` 的 role/text 和 chat 事件；无 stages/items、工具卡片、耗时 |
| 2 | 工具审批/提问应答 | `conversations.respond`（910）、`askCaller`（417）；`conversation-service.ts` | 无；前端无法批准/拒绝工具请求 |
| 3 | 中断/停止/排队 | `conversations.interrupt`（903）、`stop`（935）、`sendQueued`（871）、`cancelQueued`（868）；`chat-queue.ts`、`turn-stop.ts` | 只有单活动回合，不能中断、排队、停止后台项 |
| 4 | 附件与预览 | `attachments.begin/append/commit/read/usage/sweep`（1023-1059）、`previews.read`（504）；`attachment-store.ts`、`attachment-uploads.ts`、`previews` 相关 | 完全没有上传、落盘、授权预览、清理 |
| 5 | 会话重命名/置顶/归档后的组织 | `setPinned`（785）、`setArchived`（809）、`fork`（822）、`rewind`（836）；`conversation-service.ts`、`conversation-auto-archive.ts` | 本批补 rename/archive/delete/search；**置顶、分支、回退未做** |
| 6 | 项目发现与配置 | `projects.recent`（1218）、`projects.suggestions/describe`（1220-1222）、`projects.config/trustConfig`（1233-1235）；`project-registry.ts`、`project-config.ts`、`project-choices.ts` | 只有手动 `projects.add/list/forget`，无最近项目、建议、配置文件信任 |
| 7 | 模型/账号绑定 | `setModelProvider`（898）、`setAccount`（899）、`setOption`（894）；`model-providers.ts`、`agent-accounts.ts` | 只有全局 `provider.set`，无每会话绑定、多 provider、账号 |
| 8 | 用量与额度 | `usage.list/history/scan/forecasts/automation`（1257-1270）；`usage-service.ts`、`usage-analytics.ts`、`usage-events.ts` | 无用量事件、统计、额度告警 |
| 9 | 团队与讨论 | `squads.*`（435-449）、`discussions.*`（1313-1351）；`squad-service.ts`、`squad-store.ts`、`discussion-service.ts` | 只有顺序回复和 `squads.list/create`，无计划/控制/roster/讨论帖子 |
| 10 | 文件/Git 写操作 | `conversations.changes/diff/commit/push`（956-969）、`conversations.searchFiles`（739）；`git-service.ts`、`project-commit.ts`、`file-search.ts` | 工作区只有只读 `git.status/diff/log`，无 stage/commit/push/worktree |
| 11 | 附件之外的长期任务对象 | `tasks.*` 详情/依赖已有部分实现，但 `task_repos`、计划/验收 UI 证据在 `task-store.ts`、`task-service.ts`；`07` D02 | 已有审批状态机，但缺仓库关联、计划调度 |
| 12 | 定时/例程 | `routines.*`、`schedules.*`；`schedule-service.ts`、`routine-service.ts` | 无 |
| 13 | MCP/技能 | `mcpServers.*`、`skills.*`；`mcp-servers.ts`、`skills-library.ts` | 无 |
| 14 | 手机/渠道 | `mobile.beginPairing/confirmPairing/revoke`、渠道方法；`mobile-service.ts`、`channel-service.ts` | 无 |
| 15 | 插件 | `plugins.pageFiles/pageCall`；`plugin-service.ts`、`plugin-package.ts` | 无 |
| 16 | 通知 | `conversations.changed/deleted/chatItems/chatDelta`（1566-1574）；`conversation-alerts.ts` | 只有 `chat.event`，无跨客户端变更/删除/增量通知 |

> 计数口径校正：原版 `rpcMethods` 注册表为 **508 个请求、53 个请求域**；`rpcNotifications` 为 **71 个通知、39 个通知域**。先前从 core 全文提取的“约 1005”包含非方法字符串，不能作为请求数。Agker 的早期“约 60”同样混入通知/配置键，当前以 `scripts/framework-inventory.py` 的分派候选清单及逐项契约验证为准。方法数量不是功能完成率；名称相同不等于契约兼容（见 `07` 2.2）。

## 8. 第二批建议（10–20 项）

每项给出可验收的最小闭环，仍坚持“没有真实凭据就标阻塞”。

| # | 方法 | 参数/返回 | 需要表结构 | 主要风险 | 验收方式 |
|---|---|---|---|---|---|
| 1 | `conversations.get` | `{id}` → Conversation（含 stages 摘要） | 复用 `conversations` + `stages` 新表 | 与 list 字段漂移 | 单测：存在/不存在/归档；契约测试 |
| 2 | `conversations.messages` | `{id,before?,limit?}` → 完整 items | `conversation_items(id,conversation_id,stage_id,kind,payload,seq)` | 大消息分页与内存 | 分页无重无漏；1000 条 fixture |
| 3 | `conversations.respond` | `{id,requestId,decision,payload}` → `{ok}` | `tool_requests(id,run_id,status,payload)` | 批准竞态、重复批准 | 拒绝不执行/批准只执行一次；断连不算批准 |
| 4 | `conversations.interrupt` | `{id,reason?}` → Conversation | `chat_runs.cancel_requested` | 只停对应运行 | 两会话并发，停止不影响另一个 |
| 5 | `attachments.begin/append/commit` | 分片上传 → AttachmentInfo | `attachments(id,conversation_id,name,size,sha256,path,created_at)` + 临时目录 | 路径穿越、磁盘耗尽、孤儿文件 | 分片越界/超限拒绝；清理扫描；重启可读 |
| 6 | `attachments.read/usage/sweep` | 读回/统计/清理 | 同上 + 引用计数 | 误删仍被消息引用 | fixture 引用计数；sweep 幂等 |
| 7 | `previews.check/grant/read` | 授权后读 preview | `preview_grants(conversation_id,path,expires_at)` | 越界读取宿主文件 | 路径遍历/软链拒绝；授权过期 |
| 8 | `projects.recent/suggestions/describe` | 最近/候选目录 | `recent_projects(path,last_used)` | 泄露宿主目录列表 | 只列授权根内；排序正确 |
| 9 | `conversations.setPinned` | `{id,pinned}` → Conversation | `conversations.pinned` + 时间戳 | 列表排序兼容 | 重启保留；旧客户端忽略新字段 |
| 10 | `conversations.searchFiles` | `{id,query}` → 文件命中 | 无需新表（复用项目文件） | 大仓库全扫 | 限制项目根；超时/条数上限 |
| 11 | `conversations.setModelProvider` | `{id,modelProvider}` → Conversation | `conversation_provider(conversation_id,provider_id)` | 密钥串会话 | 两会话并发各自 provider；不回显 key |
| 12 | `usage.list/history` | 过滤参数 → 用量 | `usage_events(id,agent,provider,model,conversation_id,tokens,cost,created_at)` | 真实供应商不可得 | fixture 账本确定性计算；标“未接真实” |
| 13 | `accounts.list/status` | → 账号与登录态 | `agent_accounts(id,agent,home,site,signed_in)` | 读取其他应用私有配置 | 未登录/已登录分别验证；只读 |
| 14 | `mcpServers.list/set/test` | 配置与探活 | `mcp_servers(id,name,command,args,enabled)` | 任意命令执行 | 仅本地无害 fixture；权限提示 |
| 15 | `skills.list/enable` | 技能发现/启停 | `skills(id,path,enabled,version)` | 作用域与回滚 | fixture 目录；启停持久 |
| 16 | `schedules.create/list/cancel` | cron/一次性 | `schedules(id,cron,payload,enabled,next_run)` | 重复执行/时区 | 测试时钟；重启只执行一次 |
| 17 | `discussions.create/post/list` | 群聊帖子 | `discussions`、`discussion_posts` | 成员顺序与失败汇总 | 两成员 fixture；失败不伪装全成功 |
| 18 | `squads.plan/dispatch/control` | 计划/分配/暂停 | `squad_runs`、`squad_assignments` | 并发与交回丢失 | 暂停恢复；成员失败可审计 |
| 19 | `conversations.fork` | `{id,stageId,itemId}` → Conversation | `conversation_forks(source_id,item_id,new_id)` | 上下文串线 | 分支消息不串；重启保留 |
| 20 | `conversations.changes/diff` | `{id,project,file?}` | 复用工作区 Git | 只读误写 | 临时仓库；越界拒绝 |

建议实施顺序：1→2→3→4（会话闭环）→5/6/7（附件）→8/9/10→11/12→13/14/15→16→17/18→19/20。每项都必须先补 `methods.rs` 常量与契约测试，再改 UI。

## 9. 已验证 / 未验证清单

**已验证（本机、离线构建）**

- `cargo test --workspace` 149 passed / 0 failed / 0 ignored（多次全量重跑与 10 次 `-p agker-agents` 重跑均通过）；
- `cargo clippy --workspace --all-targets -- -D warnings` 通过；
- `cargo fmt -p agker-store -p agker-web` 执行且两包 check 通过；
- `node tests/api-settings-conversations.mjs` PASS（真实 HTTP/WS、临时数据目录、两次重启）；
- 旧结构数据库升级、幂等重启、删除级联、运行中冲突、搜索 FTS 计划均有自动化断言。

**未验证**

- NAS 上 0.1.8 用户库原地升级与回滚（未取得可用 SSH/备份副本）；
- 真实 Agent/真实供应商回合中删除被拒绝的 UI 端到端；
- 多客户端并发删除/重命名（仅有文件库多连接并发测试，不是多 UI 客户端）；
- `dist/**` 前端未改动、未做浏览器手测；本批只保证前端已调用的契约在服务端成立。
