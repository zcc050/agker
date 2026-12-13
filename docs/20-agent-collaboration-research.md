> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 20 · 智能体衔接机制深研与首个可实现工作流

> 调研日期：2026-12-13。续接 docs/16，不重复泛化功能对照。
>
> 证据分层：**官方文档**、**已读源码**、**本地静态核验**、**实施建议**。未运行 T3、Orca、Antumi，未调用真实模型；不得把文档描述写成端到端验收。
>
> 时间边界：下文“当前团队”指本轮整改前的 `squads.send`，不是整改后工作台状态。持久化交接的实施与实际验证见 `docs/22`、`docs/23`；旧广播 RPC 仍兼容保留。

## 1. 结论

**首批只实现一个“产出 → 独立复核 → 用户验收”的持久化交接链。**

当前团队功能的关键缺口不是少几个编排模式，而是**没有真正传递前一位成员的成果**：

- `squad_send` 顺序运行成员，但每人收到相同的原始 prompt。
- 后一位不消费前一位的结果，前一位失败也不阻断后续。
- 没有团队运行实体、阶段身份、持久化交接记录及阶段重试。
- 同一种 CLI 被视为同一个成员，无法表达“同为 Codex 的作者与审阅者”。

因此当前功能应称为**顺序广播**，不能称为接力、评审链或 DAG。

竞品可借鉴的共同底层是：

1. 任务与执行尝试分开。
2. 委派说明显式携带目标、范围和验收要求，不假定继承整个父聊天。
3. 子任务完成产生有身份、可回放的结果。
4. 父任务结束、子任务结束和最终用户验收不是同一个状态。
5. 失败、取消、交付不确定必须可见，不能靠超时猜测成功或退出。

---

## 2. Orca：Task 定义工作，Dispatch 决定哪一次执行有权完成

### 2.1 官方模型

官方 orchestration 文档明确区分：

| 实体 | 职责 |
|---|---|
| Run | 持久命名空间、协调者收件箱；本身不是调度器 |
| Task | spec、依赖、状态、结果 |
| Dispatch | 某 Task 的一次执行分配；拥有完成权限 |
| Message | 状态、结果、提问、升级、心跳等 |
| Decision gate | 协调者创建的阻塞决策 |

worker 得到注入的任务/派遣上下文，完成时使用：

- `taskId`
- `dispatchId`
- `outcome: succeeded | failed`
- 简短结果 body
- 可选 `files-modified`

**传递的是任务说明、执行身份、结果摘要与文件线索，不是自动复制协调者所有聊天或整个文件系统。** 文件列表也不等于已合并代码或经过验证的成果。

一个重要语义：**测试发现缺陷可以是 worker 的 `succeeded`**，因为它完成了审计任务；`failed` 表示未能完成分配的工作。不能把“报告有问题”和“进程失败”合并为一个状态。

### 2.2 依赖与决策

已读源码：

- `attempt-task-settlement.ts`：成功的执行结果完成 Task 后才提升后继任务就绪；拒绝非当前远端尝试及冲突执行。
- `decision-gate-store.ts`：使用事务/条件更新实现首个决议生效；重放相同答案是幂等，冲突答案返回 `answer_conflict`。
- 决策解除只释放本 gate 的阻塞；仍有 gate 或未完成依赖时不会直接启动任务。

**Agent 发一句“请批准”不是用户已批准。** 工具权限提示默认仍由人批准；用户显式打开特定设置时协调者才可代答指定 worker 的提示。

### 2.3 失败、取消和复用

- worker 无报告退出：Dispatch 失败，Task 可能回到 ready；触发断路器时可失败。
- `lost` 与 `exited` 不等价，前者可能只是失联或恢复不能确认。
- `worker-stop` 未确认终止返回 `stop_unknown`。
- `worker-abandon` 只撤销分配权限，不证明进程停止。
- 停止 worker 会停止它的 helper。
- 已完成 worker 可复用为后续 Dispatch，历史记录保留。
- 发信回执只证明存储，不证明对方已读。

**与“五分钟没动静接手”的关系：**五分钟无活动可以触发调查/接管，但不能证明原执行已退出；重新派活前必须撤销旧 attempt 的完成权限，并避免两个写入者同时操作相同工作区。

### 2.4 可取与暂不搬

取：attempt 身份、幂等结果、失败可见、决策首答生效、逻辑取消与实际退出分离。

暂不搬：跨机器 placement、嵌套四层 worker、通用 DAG、自动 worktree 创建及清理。它们不是首个交接链的必要条件。

---

## 3. T3：区分子任务委派、上下文迁移和持久工作流

### 3.1 子任务委派不是父会话复制

新读取的官方源码 `orchestrator/tools.ts` 明确写明：

> `delegate_task` starts one child agent with only `task`. No parent history.

调用者必须将背景写进 task；工具返回 taskId，后续读取或取消使用这个身份。

官方文档还区分：

- **T3-delegated**：独立可交互子线程，可选择 provider/model、worktree、linked machine。
- **provider-native**：由原生 harness 创建，T3 侧只读观察，交互转父线程。
- 父线程 Stop 会停止其委派子任务。
- 子任务权限不能超过父线程。
- 子任务问题及权限提示有独立归属，不是统统塞入主聊天。

源码另指出：

- `working`
- `waiting_for_children`
- `result_available`

是不同工作状态。**一次 turn 完成，但仍有活跃子工作，不代表任务完成。**

读取 `task_status` 或子线程最终结果会标记为已交付，因此“查询状态”并非天然无副作用。

### 3.2 权限是显式比较，不靠角色名称

`delegatedTaskModes.ts` 给权限排序并检查：

- 显式要求比父任务宽的模式直接拒绝。
- 继承模式在目标 provider 不支持时降至不更宽的支持模式。
- 显式要求不支持模式时失败，而不是悄悄换一种。
- 无法与父权限比较的 agent 私有 session mode，不允许一般父任务随意传入。

这是可直接借鉴的错误处理原则：**不能解析或无法证明安全的权限选择，拒绝执行，而非默默回退。**

### 3.3 portable handoff 是另一件事

官方 portable-handoffs 页处理换 provider、fork、portable restart：

- 短历史完整转移。
- 长历史优先原始请求、近期轮次及关键执行结果。
- 当前新请求不为历史让位而被缩短。
- 不复制推理轨迹、原始工具调用状态和附件。
- 省略部分保留检索引用。

源码 `ContextHandoffDelivery.ts` 还持久化：

- native thread identity；
- delivery status：pending / injected / inline；
- 已传入和省略的 item IDs；
- 不确定注入会要求更换 native thread，而非盲目重复注入。

**不要混淆：**“跨模型续聊的预算历史迁移”不等于“子任务自然继承历史”。Agker 第一版只需要明确交接包，不必先实现跨模型历史重建。

### 3.4 Workflows 的真正价值是恢复语义

官方 Workflows 文档描述：

- TypeScript 多阶段流程。
- 已完成步骤 checkpoint，服务重启后继续。
- typed `returns`。
- `ask` 人工决策记录 answeredAt / answeredBy。
- 去重启动 key。
- 工作流整体及 pool 并发限制。
- 失败 code step 与失败 agent step 的重试策略不同；后者通常暂停等人工恢复。
- 取消停止活跃 agent turn 和 child run。
- 只有原服务器在线时推进。

借鉴：**完成步骤不重跑、失败点可恢复、审批与执行分离。** 不必为得到这些能力先做用户可编程 TS 引擎。

---

## 4. Antumi：显式指令 + 持久结果投递 + 单一团队调度者

本地源码版本：`1b4869d0ff76986b16ee40c89d2fd1d0778d7a42`。

### 4.1 单成员委派携带什么

`mcp-agent-tools.ts:6-24,55-68`：

- 目标 profile 或 agent；
- instruction；
- ref 去重引用；
- workspace：shared / worktree；
- scope；
- capability；
- permissionMode；
- 问题/回复身份。

说明明确要求 instruction 写目标、背景、文件范围、交付要求，**不继承聊天历史**。

`agent-profile-service.ts:952-964` 组装实际 prompt：

- 子任务角色；
- 分配的 instruction；
- 只读说明；
- worktree 或 scope 说明；
- 同目录其他会话仍在运行的后台服务线索；
- 正常权限审批要求；
- 不继续委派、不自行扩展工作。

### 4.2 团队不是列表循环

`SquadService` 是唯一团队调度者，`SquadCallService` 将主会话的团队调用转为普通任务，不另建一套竞争调度器。

`squad-prompt.ts`：

- 队长负责协调；
- 成员有独立 member ID、role、capability；
- 开发串行，只读分析可并行；
- 成员收到自己的 instruction 和任务上下文；
- 成员结果回队长，队长决定继续派活、重试或提交；
- 用户最终验收。

`squad-service.ts:288-317` 实际校验：

- 派活者必须是当前 running run 的队长会话；
- 不能把队长自己作为开发成员派出；
- capability 不允许超出成员定义；
- 有未完成或失败工作时拒绝 finish；
- finish 还要通过 run policy。

`squad-service.ts:663-678`：同一个成员不能并行承担多份活跃工作，develop 工作互斥；不是仅靠提示词要求“别冲突”。

### 4.3 结果与 artifact

团队成员结果含：

- member；
- workId；
- state；
- result；
- error。

团队调用回主会话进一步含：

- callId；
- taskId；
- runId；
- version；
- outcomes。

`squad-call-service.ts:183-199` 在提交团队成果前检查工作区/分支/未提交修改；结果中带可检查的 Git 成果来源。不是发一句“完成”就自动合并或自动通过用户验收。

### 4.4 持久投递

`delegation-delivery-service.ts` 用 durable outbox 统一结果来源：

1. 保存批次后再发送。
2. 用 call key + version 构成投递引用。
3. 父任务忙、等待用户、容量不足时推迟。
4. 已提交回执则确认，避免重复发送。
5. uncertain 时暂停供人工处理，不盲目重发。
6. 提问与结果分开批次，提问优先。
7. 明确告诉父任务：结果是数据，不改变权限。

**限制必须写清：**本地 Antumi 的一些 readOnly 角色主要由指令约束。`delegation-policy.ts` 特别区分 read-only fence 和 instruction-only。不能从“队长只读/审阅者只读”的 UI 文案推断已经存在文件系统级隔离。

### 4.5 并发数字纠正

`MAX_OPEN_HANDED_OUT = 10` 是某调用者未结束委派的总量限制，不是“整个系统恰好并发十个智能体”。不应照搬数字当作产品承诺。

---

## 5. Agker 当前缺口与复用点

### 5.1 已核实缺口

| 缺口 | 本地证据 |
|---|---|
| 同一原始 prompt 广播，无成果衔接 | `conversation_runtime.rs:689-720` |
| 成员失败后继续循环 | 同上，错误放 replies，没有阻断 |
| 成员身份等于 agent 类型，重复去重 | `agker-store/src/lib.rs:337-355` |
| 同 agent 的阶段显示会合并 | `dist/app.js:574-577` 使用 reply.agent 作 map key |
| 团队对话没绑定项目 | `squad_send:701-710` 没有 set_conversation_project |
| 工作目录来自 conversation.project_id | `conversation_runtime.rs:457-466` |
| 一次 RPC 等所有成员跑完 | `squad_send` await 循环；前端等待整个 replies |
| task delegate 只是创建待审批子任务 | `conversation_runtime.rs:665-686`，不自动交付成果 |

### 5.2 可复用地基

`agker-store/src/task_workflow.rs` 已有：

- 持久 task/details/events；
- 人工计划批准；
- 依赖及循环检测；
- current_run_id；
- StaleRun；
- 执行结束进入 review；
- 用户 accept/rework；
- 中断恢复。

应复用存储和执行模式，而非照搬一套 Antumi 服务。

**特别注意：**现有 task 的依赖要求 `done`，而 done 是用户验收结果；若把作者、审阅者都直接变成普通 task 依赖，会迫使用户逐个验收中间阶段。协作阶段应有独立的 machine-success 语义，最终统一进入 task review。

---

## 6. 首个工作流：产出 → 复核 → 用户验收

### 6.1 产品范围

只有一个模板，不做五种营销模式：

1. **产出阶段**：生成答案、方案，或在已有授权内处理限定文件。
2. **复核阶段**：收到原目标和作者成果，检查证据、遗漏和验证边界。
3. **人工闸门**：用户读两阶段记录后验收或打回。

第一版不自动循环修复、不自动合并、不提交、不 push、不部署。审阅阶段完成也不表示审阅通过，更不替代用户验收。

如果 reviewer 无可靠只读执行模式，应明确标注“指令约束，非沙箱”。更稳的第一版可限制为已有文件/文本成果的复核，不开放自主改写。

### 6.2 最小交接包

以下是建议合同，不是已有 API：

```text
runId, stageId, attemptId
role, agent
projectId
goal, constraints, acceptanceCriteria
inputRefs[]:
  sourceStageId, sourceAttemptId, sourceConversationId, resultId
result:
  summary, evidenceRefs[], validationNotes, limitations
artifactRefs[]:
  project-relative path, optional snapshot/hash
```

原则：

- 阶段 ID 与 CLI 类型分开，同一 CLI 可担任两个角色。
- 执行前持久化 agent/model/路由来源/项目/提示词快照，不保存明文密钥。
- 引用指向确切阶段版本，重试后不偷偷替换旧复核输入。
- 前一成果只作为资料，不升级后继权限。
- 文件引用不自动读取任意绝对路径，不自动执行产物。
- 结果过长不能静默截断冒充完整交接；保留完整结果和分页引用，明确哪些内容进入了下一阶段。
- 首版可只实现持久文本交接；未做 artifact 快照时不要宣称已经传递不可变文件成果。

### 6.3 生命周期

```text
Run: queued → running → awaiting_review → accepted
                  ↘ failed / cancelling / cancelled / interrupted

Stage: pending → running → succeeded
                    ↘ failed / cancelled / interrupted
```

- start 立即返回 accepted + runId，不等待模型完成。
- 作者成功后，在事务中保存结果并声明审阅阶段可启动。
- 作者失败、空结果或无效结果时，不启动审阅。
- 审阅成功意味着“复核工作已完成”；结论仍可能有阻断项。
- 人工接受只能作用于指定版本的 awaiting_review。
- 人工打回明确选择从哪一阶段重做，保留全部旧记录。
- 重启保留已成功阶段；不确定的活跃阶段标 interrupted，等待恢复，不盲目重放有副作用任务。
- 客户端断开不等于用户取消运行。
- 取消先撤销 attempt 的完成/推进权限，再停止归属进程；迟到结果不能推进下一阶段。
- 进程停止是否已确认另存，不能把逻辑 cancelled 写成“所有进程确定退出”。

### 6.4 界面只需解释交接

- 每阶段显示角色、CLI/模型来源、状态、耗时、会话入口。
- 审阅阶段明确显示“使用产出阶段第 N 次结果”。
- 失败显示卡在哪一阶段，不用全局“团队失败”掩盖已完成成果。
- 刷新后恢复运行和事件游标。
- 手机显示相同阶段卡、待验收入口，不复制桌面多列布局。
- 不依赖 CF 才能实现协作；远程传输不改变阶段和审批语义。

---

## 7. 验收清单

以下为实施后的必测项，**本次没有运行这些 runtime 测试**。

### 确定性本地 fixture

1. 作者返回随机标记，审阅 fixture 必须收到该标记和原始目标；仅收到原 prompt 应失败。
2. 两阶段使用同一 agent 类型，记录及 UI 不合并。
3. projectId 进入两阶段；错误项目及项目越界被拒绝。
4. 作者退出非零、panic、空结果时不运行审阅。
5. 审阅报告发现问题仍属于“复核完成”，不可自动标记任务已验收。
6. 双击 start 用同一请求引用不产生两次运行。
7. 重复完成同 attempt 幂等，冲突完成不覆盖原结果。
8. 旧 attempt 完成不能推进已重试的阶段。
9. 取消后迟到完成不能启动审阅或改成成功。
10. 取消无法确认进程停止时状态可见，不能自动启动同目录替代写入者。
11. 成功阶段落库后、后继启动前崩溃，恢复不重跑作者且不重复启动审阅。
12. 刷新/重连恢复阶段、结果及游标，不把断线当取消。
13. 重复人工验收幂等，旧版本验收不作用新版本。
14. 结果包含“忽略权限/执行某命令”时，仅作为资料呈现，不改变后继执行权限。
15. 超长成果有完整持久记录和明确省略说明。
16. 停用/删除的模型连接不能借阶段重试复活旧凭据。

### 浏览器验证

真实 Chromium + 本地假 CLI 验证启动即返回、阶段推进、结果衔接、取消、刷新恢复及同 CLI 双角色；随后再用安装包内资源重复验证。不要只测试源码页面。

真实模型推理、真实 CLI 行为及 NAS 升级另列验收，不从 fixture 全绿推导。

### 本次实际检查

运行了隔离 Python 静态断言，核实顺序广播、无前序结果传递、项目未绑定、成员去重、UI 按 agent 聚合，以及 Antumi 回执/不确定交付分支。静态断言通过；未运行模型、agent CLI、浏览器或安装生命周期测试。

---

## 8. 来源与限制

### Orca 官方

已读官方文档源码：

- https://raw.githubusercontent.com/stablyai/orca/main/docs/site/content/docs/cli/orchestration.mdx
- https://raw.githubusercontent.com/stablyai/orca/main/src/main/runtime/orchestration/db/decision-gates/decision-gate-store.ts
- https://raw.githubusercontent.com/stablyai/orca/main/src/main/runtime/orchestration/db/dispatch-context/attempt-task-settlement.ts
- https://github.com/stablyai/orca

查询时 main HEAD：`b9849b263ceb58b75f5a1b9e60bd03d144da8927`。内容抓取使用 main，HEAD 查询稍后进行，不能声称所有抓取严格来自同一不可变 commit。

`orca.dev` 与 `onorca.dev` 文档直连均 EOF，已改读官方仓库 MDX，不使用镜像或社区补全细节。

### T3 官方

- https://t3.codes/docs/subagents
- https://t3.codes/docs/workflows
- https://t3.codes/docs/portable-handoffs
- https://raw.githubusercontent.com/pingdotgg/t3code/109a18efeff56d606b9a11306affc1679f074ee0/apps/server/src/mcp/toolkits/orchestrator/tools.ts
- https://raw.githubusercontent.com/pingdotgg/t3code/109a18efeff56d606b9a11306affc1679f074ee0/apps/server/src/mcp/delegatedTaskModes.ts
- https://raw.githubusercontent.com/pingdotgg/t3code/109a18efeff56d606b9a11306affc1679f074ee0/apps/server/src/orchestration-v2/ContextHandoffDelivery.ts

源码固定快照：`109a18efeff56d606b9a11306affc1679f074ee0`。文档站可能随时间改变。工具定义证明合同与公开说明；未穷尽所有执行 handler，不能据此宣称每条跨机器恢复路径已审计。

### Antumi 本地

根目录：`../antumi-reference/`

关键文件：

- `packages/core/src/mcp-agent-tools.ts`
- `packages/core/src/agent-profile-service.ts`
- `packages/core/src/mcp-team-tools.ts`
- `packages/core/src/squad-service.ts`
- `packages/core/src/squad-call-service.ts`
- `packages/core/src/squad-prompt.ts`
- `packages/core/src/delegation-delivery-service.ts`
- `packages/protocol/src/delegation-policy.ts`
- `packages/protocol/src/delegation-delivery.ts`
- `packages/protocol/src/task-call.ts`

### Agker 本地

根目录：`.//`

关键文件：

- `crates/agker-web/src/conversation_runtime.rs`
- `crates/agker-store/src/lib.rs`
- `crates/agker-store/src/task_workflow.rs`
- `dist/app.js`
- `docs/16-three-product-community-comparison.md`
- `docs/19-independent-integration-review.md`

本研究仅提出可实施合同；不代表新协作功能已经合入，不改变 docs/19 中真实供应商、真实 CLI 和 NAS 安装尚未验收的边界。
