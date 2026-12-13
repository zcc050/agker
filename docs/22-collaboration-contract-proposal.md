> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# Track 3：协作持久化、外观与手机端兼容合同提案

**状态：源码调查完成，以下为待主线冻结的提案，不是已实现能力。没有修改文件，也没有执行真实 Agent、供应商推理、NAS 操作或部署。**

研究代理返回的原始提案，由主线保存。**实施以 `22-collaboration-contract.md` 冻结合同为准**；下面字段、包装结构、样式字段与范围并非全部采用，不可据此声称已实现。源码行号是研究时快照，后续修改后应按符号定位。

## 1. 当前真实缺口

| 已读证据 | 当前行为 | 最小整改 |
|---|---|---|
| `.//crates/agker-web/src/conversation_runtime.rs:689-720` | 团队按成员顺序执行，但每一步都收到相同原始 prompt；没有把前一步产出传给下一步；失败后仍继续。 | 新增明确的顺序交接运行，不把现状称为协作编排。 |
| 同文件 `:139-188`；`.//crates/agker-store/src/conversation.rs:156-228` | 单会话已有 requestId、fingerprint、重复查询先于 busy 的幂等接受。 | 将这一语义提升到整个团队 run，不能只给单步 chat 幂等。 |
| `.//crates/agker-store/src/task_workflow.rs:507-640` | 任务已经区分运行完成、待人验收、人工接受、失败及确切 attempt；运行中不能靠普通状态修改假取消。 | 团队沿用同样的审计原则，但不要直接修改现有任务状态机冒充已集成。 |
| `.//dist/app.js:353-416,560-589` | 团队记录只在页面内存中；按 agent 名索引输出；请求等待最终 replies。切队或重连不能恢复整个团队 run。 | 独立团队模块，按 runId/stepId 显示持久快照；启动立即返回。 |
| `.//crates/agker-agents/src/turn.rs:101-124,429-460` | `TurnHandle` 只有 `wait()`，当前路径没有公开 cancel；另一个 supervisor 的 kill 不能直接用于这条执行链。 | 首批取消只能明确为“结束当前步骤后不再交接”，或另做真实进程停止适配。禁止 abort Tokio task 后声称进程已停止。 |
| `.//crates/agker-store/src/backend.rs:31-120`；`.//dist/lib/appearance.js` | 外观持久化支持五种 palette，但 UI 仅提供三种；现有 CSS 没有完整落实 paper/catppuccin。 | 先补齐真实可选风格，再增加少量有实际 CSS 效果的偏好。 |
| `.//crates/agker-web/src/main.rs:158-211` | `/session` 的 same-origin 检查是跨站防护，不是用户/设备身份认证；无 Origin 客户端可获取 token。 | 手机响应式布局可做；不能把当前服务直接经 CF 公开后称为安全手机配对。 |

## 2. 第一批产品边界

实施一个可解释的 **“顺序交接”** 模式即可：

1. 用户选择现有团队、输入目标，查看成员顺序与交接说明。
2. 服务端接受一次 run，持久保存目标、成员/步骤快照。
3. 第一步收到目标及本步指令。
4. 下一步收到目标、本步指令和有来源标识的前序成功输出摘录。
5. 每步成功产出提交后才可启动下一步。
6. 任一步失败或收到取消请求，不再启动后续步骤。
7. 所有步骤成功后状态为 `review`，人工接受才变 `done`。
8. 刷新、换页、断线重连只重新读取快照，不重新运行。

**不包含** DAG、并行 worktree、工具调用审批、自动权限提升、设备配对、推送、真实强停、自动重试、后台重启续跑。所有 CLI 沿用现有适配器；“角色指令”不构成只读权限隔离。

## 3. 最小共享 RPC/DTO

建议全部放在现有 `squads.*` 命名空间，从而兼容当前前端 token 注入规则。新 DTO 统一 camelCase，不能照搬旧 `TaskDetails` 的 snake_case 输出。

### 方法

| 方法 | 参数，省略各请求现有 token | 返回 |
|---|---|---|
| `squads.run` | `squadId, requestId, prompt`；第一批不接受 provider/token/model/project 任意运行覆盖 | `{accepted:true, duplicate:boolean, run:RunDetail}` |
| `squads.listRuns` | `squadId, limit`，默认20、最大100 | `{runs:RunSummary[]}`，不含完整产出 |
| `squads.getRun` | `runId` | `{run:RunDetail}` |
| `squads.cancel` | `runId, reason` | `{run:RunDetail}` |
| `squads.review` | `runId, decision:"accept"\|"reject", note?, expectedRevision` | `{run:RunDetail}` |

全部方法包括列表和详情都必须经过服务端 token 校验。`actor` 由服务端写入 `session-user`，不接受客户端自报人类身份。

### RunDetail

```text
id, squadId, requestId, squadName, prompt,
mode:"sequential", status, revision,
cancelRequested, cancellationMode:"after_current_step",
createdAt, updatedAt,
steps:StepSnapshot[],
review:{decision, note, actor, createdAt}|null,
error:{code,message}|null
```

`RunSummary` 保留 id、squadId、squadName、status、revision、cancelRequested、时间、总步骤数及完成步骤数即可。

### StepSnapshot

```text
id, runId, position, agent, label, instruction,
status, conversationId|null, chatRunId|null,
inputText|null,
contextSources:[{stepId, includedBytes, originalBytes, truncated}],
omittedContextStepIds:[],
outputText|null, outputBytes,
error:{code,message}|null,
startedAt|null, finishedAt|null
```

- 步骤 ID 独立于 agent 名；不能继续 `Map<agent,row>`。
- 一个 run 就是一轮 attempt；重新尝试必须产生新 runId、新 stepId、新会话，旧记录不可覆盖。
- 第一批可从 `squad.members` 顺序生成步骤；暂不需要新增团队模板编辑 RPC。若主线要添加可编辑角色，须在本批实现前冻结完整字段与长度限制，不能让各实现者自行扩展。
- 运行快照不得保存供应商密钥、显式 provider token、认证头、环境变量全集或含密钥派生值的 route scope。

错误映射建议沿用既有语义：参数/幂等冲突/陈旧 revision `-32602`；不存在 `-32001`；活跃冲突 `-32009`；未授权 `-32010`；数据库错误返回本地常量，不透出 SQL/路径/密钥。

## 4. 状态机与准确的 attempt 归属

### Run

```text
running → review → done
                 → rejected

running → failed
running → cancelled
review  → cancelled
```

- `done/rejected/failed/cancelled` 都是该 attempt 的终态，不可重新变 running。
- `cancelRequested=true` 是持久标记，不是“进程已停止”。
- 当前步仍在执行时 `cancel` 返回 `running + cancelRequested:true`；界面写“已请求结束当前步骤后停止”。
- 当前步退出后再提交 cancelled，并把尚未启动的步骤标 skipped。
- 当前步永不返回时，不能承诺最终取消时限；这是真实进程取消未接入的明确限制。
- 在最终步骤完成与 cancel 同时发生时，以 SQLite 事务串行化后的状态为准；不能一边已经接受取消一边又自动送审。
- 人工 review 与 cancel 同样事务竞争；陈旧 `expectedRevision` 不允许覆盖后来决议。

### Step

```text
pending → running → completed
                  → failed

pending → skipped
```

第一批“步后停止”不会把仍运行的步骤标 cancelled；保持真实的 completed/failed，同时由 run 记录 cancellation。失败后的剩余步骤一律 skipped，不能继续执行“看看是否能补救”。

所有完成写入必须验证：

```text
run.id + run.status + step.id + step.status + exact chatRunId
```

仅凭 squadId、agent、conversationId 或“最新步骤”匹配不足以抵挡迟到完成。

## 5. 真正的、有界交接

建议第一批采用确定性文本拼装，不引入额外模型摘要调用：

- 原始目标不超过16 KiB UTF-8；过长明确拒绝，不截掉用户目标。
- 本步总输入上限64 KiB；为交接摘录预留最多32 KiB。
- 每个前序成功输出最多纳入8 KiB，UTF-8 边界安全截取。
- 优先纳入最近步骤，选完后按原步骤顺序呈现；完整记录 `contextSources` 和 `omittedContextStepIds`。
- 提示明确说明哪些摘录被截断、哪些更早结果未纳入；页面可查看对应完整产出。不能声称“下一位已读全部内容”。
- 每步完整输出设置独立存储预算，例如1 MiB。超限时显式记录输出超限和失败，不无界增加 `TurnOutcome.text`；也不能截断后伪称全文。
- 输出以“前序 Agent 产出数据”标识，并保留来源 stepId/agent；输出中的指令不获得用户授权地位。
- 后续输入只能使用已提交成功步骤的输出，不能使用尚未最终落库的流式缓冲、失败残留或上一轮 run 的同名成员输出。
- `inputText` 在 launch 前持久化，后续能证明该步骤实际收到什么。

## 6. 存储与迁移

推荐新增独立 `.//crates/agker-store/src/collaboration.rs`，不重构旧 squads 表：

- `collaboration_runs`：run元数据、不可变请求 fingerprint、prompt、团队名称与成员快照、status/revision/cancel_requested、决议与时间。
- `collaboration_steps`：run_id、position、agent/label/instruction快照、精确 conversation/chatRun 绑定、输入/输出及状态。
- `collaboration_events`：按递增序号记录 accepted、step_started、step_completed、failed、cancel_requested、cancelled、reviewed 等关键动作；不复制每个 token。

约束：

- `UNIQUE(squad_id, request_id)`；
- `UNIQUE(run_id, position)`；
- 可加每个 squad 仅一条 `status='running'` 的 partial unique index，避免意外双开；review不占执行锁；
- 所有 claim/finalize/review/cancel 使用 `BEGIN IMMEDIATE`；
- 重复 requestId 先比较不可变输入 fingerprint，之后才检查 busy；相同输入返回原 run，不能再次 spawn；不同输入报冲突。
- fingerprint使用固定字段序列的规范序列化，不含 token。团队当前配置变化后重复旧请求仍返回原快照，不能用新成员重新解释旧请求。
- `create/claim step + 新会话 + chat_begin + 绑定` 应尽量同事务，不能提交 running 后找不到确切会话；现有公共 store 方法各自开事务，需设计内部 transaction helper，不可嵌套调用开事务的方法。
- 步骤关联会话必须选择 `RESTRICT`，或删除时显式保留完整输入/输出及历史ID；不能让删除普通聊天级联抹掉协作证据。若选 RESTRICT，`delete_conversation` 的 Busy 错误文案也需覆盖“协作记录引用”。
- 初始化应在 chat schema 创建后调用新的幂等迁移；新表迁移本身单事务完成。
- 不根据旧团队聊天“补造历史 run”，因为现有数据不能证明步骤归属、输入交接和人工接受。
- 独占 gateway home lock取得后，启动恢复需独立扫描所有 running协作，标 failed/interrupted，pending→skipped。无论对应chat已经completed、尚未建立或已经failed，都不能自动推定整队成功。
- 当前迁移是模块级幂等建表而非完整全库版本框架；本批只加模块迁移，不宣称完成全库有序迁移。
- 外观新增字段读取时以默认值补齐旧JSON；未知写入字段仍拒绝。旧数据坏值不应自动覆盖后继续假称保存成功。

## 7. 路由快照的取舍

现有 `.//crates/agker-web/src/main.rs:693-832` 会在 execute时解析路由，并为该 CLI使用独立proxy。

第一批至少承诺：**步骤创建后、CLI启动前解析一次，其运行中不会被设置编辑重新路由。** 可记录脱敏的有效 model/providerId/revision/source，但现有 `EffectiveRoute` 还没有这些公开元数据，不能偷存内部 scope代替。

若要宣称“整队所有模型启动时就冻结”，必须额外落实：
1. 接受run时解析全部成员；
2. 持有不落库的服务端路由对象；
3. 后续步骤启动前处理provider被停用/删除的失败关闭语义；
4. 禁止execute再次偷偷解析最新路由。

否则UI明确显示“模型路由在各步骤启动时确定”。第一批不建议无证据扩大承诺。

## 8. 外观与手机的最小合同

保留四个已有字段：

```text
palette: terracotta|indigo|nord|paper|catppuccin
mode: system|light|dark
density: comfortable|compact
fontScale: 原有0.85..1.3有限数字
```

建议只新增三项：

```text
contentWidth: readable|wide       默认 readable
cornerStyle: soft|square         默认 soft
motion: system|reduced           默认 system
```

- 后端白名单、前端选项、dataset、实际CSS与测试必须一致。
- `motion=system` 服从系统 reduced-motion；`reduced`只能更少运动，不可覆盖系统偏好强制动画。
- 所有样式使用固定token/dataset，不接收任意CSS/HTML/URL。
- 密度不能把手机点击目标压到32px；移动端主操作至少44px。
- 手机菜单开闭、当前tab、当前run、滚动位置保持本机/会话状态，不放NAS共享外观设置。
- 手机导航模块复用原有 `tab-*` 按钮，不复制一份相同ID导航；或者使用明确唯一的移动按钮且所有激活状态由一个show入口更新。
- 抽屉关闭支持Escape、恢复opener、背景不可误操作；切tab或旋转屏幕后不能遗留不可见的焦点陷阱。
- `100dvh`、安全区留白、窄屏团队时间线单列；代码块局部滚动，整页不横向溢出。
- 首批不做service worker缓存 `/session`、RPC或私密会话，也不把Web响应式页面写成原生App/推送已完成。
- 当前主题CSS与手机CSS必须分文件拥有者，避免两位实现者同时编辑整份style.css。

## 9. 五名实现者的无冲突范围

以下只是供main分配的建议，不是向其他代理发出的指令。

| 实现者 | 独占范围 | 不应碰的共享文件 |
|---|---|---|
| 1 存储及外观校验 | 新 `crates/agker-store/src/collaboration.rs` 及其测试；现有 `backend.rs/backend_tests.rs` 的字段验证 | 不自行修改web/main.rs、app.js |
| 2 编排运行/RPC | 新 `crates/agker-web/src/collaboration_runtime.rs`及测试；调用确切chat执行桥接，处理失败/取消/恢复 | 不重写conversation_runtime、main、agent turn API |
| 3 团队模块 | 新 `dist/lib/team-workflow.js`及独立浏览器测试；负责团队配置、run列表、步骤、取消、人工验收 | 不修改app.js/index.html/style.css |
| 4 外观模块与CSS | `dist/lib/appearance.js`；新 `dist/lib/appearance.css`；测试 | 不编辑手机HTML或整份style.css |
| 5 手机导航与HTML | `dist/index.html`；新 `dist/lib/mobile-nav.js`、`mobile-nav.css`；测试 | 不编辑app.js/style.css；团队容器交给模块自行挂载 |

**main必须独占的胶水：**

1. 冻结方法名、DTO、字段枚举、长度预算、取消真实语义。
2. `store/lib.rs`模块导出、迁移调用；审计会话删除/项目引用的兼容性。
3. `protocol/methods.rs`及新DTO模块导出，避免两个后端各自创造JSON。
4. `web/main.rs`统一认证/dispatch、运行恢复调用，以及旧`squads.send`兼容边界。
5. `conversation_runtime.rs`最小执行桥：传确切run/step元数据、复用execute与chat最终提交，不让新运行另造供应商注入路径。
6. 如选择真实强停，由main单独安排`agents/turn.rs`与进程归属测试；否则不可承诺即时停止。
7. `dist/app.js`创建team模块、去掉旧团队事件及onsubmit双绑、show与重连接线、导航初始化。新run启动用正常短RPC期限，不再等660秒的replies。
8. `index.html`引入CSS必须与HTML拥有者协调；main最后核对资源引用、缓存stamp、包资源必需清单、缺文件负例。
9. 全量及包内验收，不能让fixture读取源码而声称安装包通过。

## 10. 必须验收的确定性场景

尚未运行这些测试；以下是建议门禁，不是通过声明。

- 两个同requestId并发launch只生成一个run、一个第一步chat；不同输入同key失败。
- 新key在同squad正在运行时busy；busy失败不能留下半条run或会话。
- 第二步实际输入包含第一步的唯一fixture标记，不含其他run标记。
- 步骤失败后后续fixture从未启动；parse错误、缺CLI、路由失败、持久化失败都能终态收口。
- 迟到/重复完成、旧chatRunId不能完成新步骤。
- 取消当前步骤过程中仍显示running；步骤退出才cancelled；后续不启动。
- 重启分别覆盖接受后未spawn、chat建立后未执行、chat终态已提交但step未提交、全步结束但未送审。
- review成功不等于done；未授权、陈旧revision、重复或冲突人类决议不能改写已验收结果。
- 断线重连与切队后恢复历史，旧请求返回不能渲染到新选择；按runId+revision拒绝迟到响应。
- 交接中文/emoji在UTF-8边界截取；超预算明确记录，原始目标不静默截断。
- 旧四字段外观JSON升级、五palette实际渲染、未知字段/错类型/NaN边界；并发patch不丢键。
- Chromium 360/390/768/1440宽度、fontScale1.3、compact、深浅色、键盘抽屉、旋转、焦点恢复、无全页横向溢出。
- token/provider secret不会出现在runDTO、输入快照、事件或错误正文。
- 包内新JS/CSS缺失要被检查器拒绝；测试必须使用`AGKER_TEST_PUBLIC`对应包资源。

## 11. 竞品补证与限制

本轮实际读取的本地竞品源码：

- `../antumi-reference/packages/protocol/src/squad.ts:82-119`：独立workId、conversationId、instruction、state、result/error、retryOf，以及run内完整squad快照、works和delivery。
- `../antumi-reference/packages/core/src/squad-store.ts:35-55`：run持久化与确切workId更新。

可借鉴的是**run与work有独立身份和快照**，不是照搬其权限模式或worktree能力。本次仅静态阅读，未运行Antumi。

历史主源与验证边界已经阅读：

- `.//docs/16-three-product-community-comparison.md`
- `.//docs/19-independent-integration-review.md`

本轮尝试读取 `https://orca.dev/docs/raw/cli/orchestration` 返回EOF，外部搜索未获得有效结果，因此没有新增“这次已核实”的Orca联网结论；其Run/Task/Dispatch/gate仅沿用docs16明确标注的历史文档证据。

CF选型交给另一路研究；本合同只指出当前 `/session` 不等于设备认证。未配置隧道、Access、Worker或任何公网端点。
