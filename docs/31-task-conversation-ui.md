> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 任务主线会话导航

## 语义边界

默认导航按任务 ID 分组，而不是把会话按时间平铺，亦不通过同名标题、项目、目录、worktree 或协作消息引用猜测任务归属。没有关联的会话保留在「未关联会话」。项目与时间仍是可选视图。

任务是要求、审批及验收的主线；执行轮次、讨论会话、Agent 原生 session、目录与 worktree 是不同概念。一个任务可以有多个执行会话，同一个会话也可以出现在多个执行轮次中。重做不覆盖旧轮次。

## 冻结的数据契约与接线

使用后端确认的唯一关联读取方法 `tasks.conversations({taskId?: string})`，返回 `{links}`。每条 link 为：

- `taskId`, `conversationId`：明确关联的两个实体 ID。
- `runId: string | null`：执行轮次 ID；讨论为 null。
- `kind: 'execution' | 'discussion'`，`source: 'task_audit' | 'explicit'`。
- `createdAt`：毫秒时间戳。
- `conversationExists: boolean`：历史关联的会话是否仍存在。

任务标题和状态来自 `tasks.list`，会话标题、归档、Agent 等来自 `conversations.list`。不使用任务详情中的最后 `conversation_id` 推导全历史。协作通知、消息内容及标题中的 ID 不属于关联数据源。

`createConversationList` 新增可选回调 `openTask(id)`。main 在 app 中切任务 tab 后调用 `taskBoard.open(id)`，并在 index 中将 `conversation-grouping` 默认选项设为 `task`，保留 `project`、`time`。

`createTaskBoard` 第五参为可选对象 `{onConversationsChanged, currentConversationId}`。main 分别接会话列表刷新与当前选中 ID。原四参调用兼容。任务变化与讨论创建后回调列表刷新。

详情的「开始任务讨论」使用 `conversations.create({taskId, title, agent})`；只有后端原子创建成功才打开返回的 conversation。该入口不会执行 `tasks.run` 或绕过审批。没有 taskId 的既有普通创建入口保持不变。

## 导航行为

- 默认所有任务有独立组头，相同标题不合并；无会话的任务保留主线入口。组头打开任务详情，不会替换当前会话或草稿。
- 侧栏同一个任务中的相同 conversation ID 仅显示一行，标注执行次数；详情按每条 execution link 显示一个入口和完整运行标识，保留重做和同会话多 run 的区别。入口打开完整会话历史，不虚构跳转到某个 run 的 RPC。
- 不可用历史 link 显示为不可点击文字，不拿其他会话补位。关联读取失败有错误和重试；已有可用会话仍显示，首次读取失败的普通组明确写「关联待重试」，不声称后端不支持等于无关联。
- 搜索调用既有 `conversations.search`，会话标题/正文最多 50 条；额外按明确 task link 纳入任务标题匹配的会话，结果仍按任务分组。搜索不是全量消息分页；不宣称超出后端 limit 的结果完整。清空搜索恢复全列表，旧请求响应不能覆盖新查询。
- 使用中/已归档只过滤会话，不解除 task link。详情可直接打开归档会话；归档当前会话不选择另一个会话、不清空草稿。
- 刷新和状态事件保留侧栏滚动、会话/组头键盘焦点；文本增量不重建列表；展开的菜单不会被后台刷新拆掉。搜索、分组、归档不调用 openConversation。
- 会话选择、重连与草稿继续走 app 的 openConversation 和 conversation-feed 的持久草稿，草稿键仍为 conversation ID，不改成 task ID；两个执行会话的未发送草稿不会互相覆盖。
- task-view 的全部会话跳转都尊重任务表单未保存修改提示。手机入口复用同一回调和 native dialog，不创建桌面专属的任务导航逻辑。样式由设计模块负责。

## 三份新同步源码对照

这些实现是对照，不是把不同产品的实体硬对应。

- **Antumi `5f88e6df`**：`packages/core/src/task-service.ts:709–725` 实际 redo 原地保留 task，保留 chat，把旧计划归入 attempts 后回到 pending。`packages/protocol/src/task.ts:63–70,104–146` 将 attempt 与 Task/conversationId 分开。不能沿用落后架构文档所说的「重做必新建任务」，也不能照搬其同 chat 设计抹掉 Agker 多会话审计。
- **T3 Code `1b9162fb3b74d9b80a16d4107f7a3ea908f00e94`**：`apps/web/src/components/Sidebar.logic.ts:1190–1213` 用 environment/project 明确 ID 分组；`Sidebar.tsx:1187–1213,1533–1544` 区分未发草稿、实际 thread 和原位提升。`packages/client-runtime/src/state/threadList.ts:97–144` 单独处理归档与内嵌会话。它没有可直接等价于 Agker 任务审批板的业务 task 父层，workflow/subagent lineage 亦不能当作任务归属。借鉴的是身份稳定、草稿独立与反向状态可见，不照抄分区实体。
- **Orca `402c22c7463caa02686e80388ef93273cf6d4fd4`**：`src/renderer/src/components/task-page/use-task-page-workspace-actions.ts:25–70` 用明确外部 work item 字段定位工作区；`src/shared/worktree/types.ts:95–133` 的 linkedItems 与 workspace/项目关系不是 run 历史。`src/shared/agent-session/lifecycle/agent-session-record.ts:62–68,125–176` 将会话 location/provider identity 分开。借鉴明确关系与可回到主线，不声称任务即 worktree，也不把 tab 当原生 session。

## 可复现验证

运行 `node tests/task-conversation-ui.mjs`。脚本自建仅监听 loopback 的内存 DTO 夹具和真实 Chromium，不调用外部模型、NAS 或真实凭据，不修改其他共享 fixture；退出在 finally 中关闭 browser 和 HTTP server。支持 `AGKER_PLAYWRIGHT_MODULE` 与 `AGKER_TEST_BROWSER_EXECUTABLE` 指定本机安装。

覆盖：同名任务隔离；无关联但同名的普通会话；两轮会话及同会话额外 run；缺失历史；任务重做后旧入口保留；正文/任务标题搜索与迟到搜索竞态；归档保持当前选中；归档详情入口；不同会话草稿、重连及重载恢复；390px 手机点击创建显式讨论；关联失败重试；项目/时间选项。夹具使用实际 dist 模块和 style.css/mobile.css，不是手写替代 UI。

稳定选择器：`.conversation-group[data-task-id] [data-action="open-task"]`、`[data-group-key="unlinked"]`、`#task-conversations > li[data-conversation-id][data-kind][data-run-id]`、`#task-conversation-actions [data-action="task-discussion-create"]`。后端持久化与真实 Rust→SQLite 的验证由独立集成夹具覆盖，本脚本通过不等于已验证该层。
