> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 任务与会话关系合同

状态：2026-12-13 与主线、任务导航前端冻结。Store 实现位于 `crates/agker-store/src/task_conversations.rs`。本合同新增独立查询，不改变旧 `Conversation`、`Task`、`TaskDetails` 字面量与旧列表返回形状。

## 1. 模型与证据

- 一个任务可以拥有多个执行 attempt，以及零到多个普通讨论会话。普通会话仍可以完全不关联任务。
- `task_details.conversation_id` **只是最后一次执行会话指针**，保留跨返工的旧值；不是全部历史，也不证明当前 attempt 已经创建会话。
- 执行归属只接受服务端 `task_events.kind='conversation_attached'` 中明确的 `task_id + run_id + conversation_id`。不能从标题、消息正文、客户端事件的 `taskId`、CLI session、项目相同或最后一次指针猜测归属。
- 同一 task/run/conversation 的重复审计只投影一条，`createdAt` 为最早绑定时间；同一 conversation 对应不同 run 时保留多条，不能按 conversation ID 去掉 attempt 历史。
- 普通任务讨论通过创建时的显式 task ID 原子记录在 `task_discussion_conversations`。不提供把任意已有会话重新归属到任务的 API。
- 协作步骤引用不自动等于任务归属；协作会话没有可证明任务边时留在未关联集合，不通过 squad、title 或消息内容推断任务。

## 2. JSON RPC（主线负责网关接线）

### `tasks.conversations`

参数：`{}` 或 `{ "taskId": "任务 ID" }`。省略 taskId 返回全部关系；指定 taskId 必须存在，否则返回任务 not-found 错误，不伪装成空数组。

```json
{
  "links": [
    {
      "taskId": "task-1",
      "conversationId": "conversation-old",
      "runId": "attempt-1",
      "kind": "execution",
      "source": "task_audit",
      "createdAt": 1797120000000,
      "conversationExists": false
    },
    {
      "taskId": "task-1",
      "conversationId": "conversation-current",
      "runId": "attempt-2",
      "kind": "execution",
      "source": "task_audit",
      "createdAt": 1797120100000,
      "conversationExists": true
    },
    {
      "taskId": "task-1",
      "conversationId": "conversation-discussion",
      "runId": null,
      "kind": "discussion",
      "source": "explicit",
      "createdAt": 1797120200000,
      "conversationExists": true
    }
  ]
}
```

`createdAt` 是 Unix epoch 毫秒，与已有 `Conversation.created_at` 同单位。关系返回稳定按 `taskId, createdAt, conversationId, runId` 升序；前端可展示自己选定的组顺序，但不能改变归属。两种合法组合固定为 `execution/task_audit/非空runId` 和 `discussion/explicit/null`。

Store 接口：

```rust
pub fn task_conversation_links(
    &self,
    task_id: Option<&str>,
) -> Result<Vec<TaskConversationLink>, TaskWorkflowError>;
```

### `conversations.create` 的可选字段

在现有创建参数之外允许 `taskId?: string`。缺省仍走原普通聊天路径；存在时走以下原子 Store 方法，保留现有 Conversation 返回形状：

```rust
pub fn create_task_conversation(
    &self,
    task_id: &str,
    title: &str,
    agent: Option<&str>,
) -> Result<Conversation, TaskWorkflowError>;
```

该方法验证任务存在、title/agent 基本长度与空值，单个 immediate transaction 写入 Conversation、搜索索引和讨论关系。任一写失败全部回滚。它不创建 TaskRun，不提交计划，不批准计划，不更新任务 status/current_run_id/approved/最后执行指针，也不把讨论产生的普通 ChatRun 伪装成 TaskRun。

鉴权与可见范围、网关 token、project/provider/native-session 策略及 SQL limit/pagination 留给主线统一处理。本 Store 当前是单数据库/单网关身份模型，没有 user 列；新接口不声称新增了多用户隔离。不得把“能查询 taskId”当成绕过网关身份检查的依据。

## 3. 导航组合

1. `tasks.list` 提供任务组头 ID、title、status、parent 等已有信息。
2. `conversations.list` 提供真实会话的标题、agent、时间与 archived。
3. `tasks.conversations` 是唯一分组归属源。按明确 taskId 连接，不能回退到标题或 task_details 最后会话。
4. 没有关系边的会话保持普通对话入口；不要求每条聊天必须先建任务。
5. `conversationExists=false` 代表历史会话已经被删除，只能显示不可用历史，不能尝试打开同名会话或创建替代会话。
6. task/run 下的多个入口必须保留 run ID，即使它们指向同一个 conversation。会话去重仅可用于顶层会话展示，不能让执行历史丢 attempt。
7. 新接口不新增事件类型。主线沿用现有 task/conversation 更新通知或用户动作后刷新；不能假设有新的 relation notification。

## 4. 归档、删除与孤立关系

| 情况 | 行为 |
| --- | --- |
| 归档执行或讨论会话 | 关系不变，按现有 archived 视图控制显示；不改变任务运行与审批 |
| 删除运行中聊天或当前运行任务引用的会话 | 维持已有 Busy 保护 |
| 删除非运行的执行会话 | 维持旧行为：清掉 task_details 指针，保留 append-only task audit；查询返回 `conversationExists=false` |
| 删除显式 discussion 会话 | 拒绝，提示使用归档；应用检查和 `ON DELETE RESTRICT` 同时保护 |
| 删除协作历史会话 | 维持原协作历史保护 |
| 删除有 discussion 关系的任务 | 外键 RESTRICT，不级联删除讨论或抹掉关系 |
| 删除有 execution attachment 审计的任务 | trigger 拒绝，避免 task_events 级联删除导致归属证据丢失 |
| 普通未关联聊天 | 仍按原有聊天归档/删除规则，不受任务要求限制 |

本轮不新增任务删除、任务归档或关系解绑 RPC；取消任务不是删除任务，也不是归档会话。没有归属证据的遗留聊天保留为普通对话，不自动修补。遗留 audit 即使指向已不存在的 conversation，也保留为 missing。新写入 task attachment 拒绝其他任务的执行会话、任何显式 discussion 或协作步骤会话；协作步骤同样拒绝占用任务执行/讨论关系。相同任务不同 attempt 使用同一执行会话仍可记录，重试相同绑定幂等。

## 5. 迁移与重启

- 启动幂等创建 `task_discussion_conversations`、其任务索引、执行 attachment 反查索引及任务历史删除 trigger。
- execution 关系直接投影已有审计，不复制回填，不对未证明关系的旧数据强制加 unique 约束，也不因历史歧义令数据库升级失败。
- 迁移不改任务审批状态，不触发任务恢复，不假造已完成执行；运行恢复仍由主线独占启动锁后的既有恢复逻辑处理。
- 旧审计中重复 attachment 以三元组幂等投影；历史不同任务若本就共享 cid，读接口如实返回旧证据，不重新归属。新绑定不允许继续制造跨任务歧义。

单测覆盖多 attempt、相同 cid 不同 run、返工未 attach、同名未关联对话、归档、missing 历史、讨论删除和任务删除保护、跨任务/协作绑定拒绝、原子回滚、筛选隔离，以及原 schema 升级后连续三次重开状态与审批不变。

## 6. 三仓源码参考（只读、不等于复制其模型）

- Antumi：`.tmp/research-round2/antumi/packages/protocol/src/task.ts:63-69,125-140` 明确区分 attempts、旧 derivedFrom 与 conversationId；`packages/core/src/task-service.ts:712-724` redo 追加 attempts。Agker 必须尊重自己的 attempt 审计，不能把其单 conversation 字段照抄成全历史。
- Orca：`.tmp/research-round2/orca/src/cli/orchestration/tasks/task-handlers.ts:46-68,100-117` 创建任务保留明确 parent/run 上下文，显示 task.id 以及 dispatch_id/assignee_handle，而不是用标题猜任务身份。
- T3 Code：`.tmp/research-round2/t3code/packages/contracts/src/threadSearch.ts:30-31` 搜索结果明确提供 threadId/projectId；`threadMetadataMcp.ts:47,61` threadId 是显式查询/返回字段。可借鉴明确 ID 关联，不应混用 project/thread/task 身份。
