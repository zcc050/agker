> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 16 · T3 Code / Orca / Antumi 三产品对照与社区功能候选

> 调研日期 2026-12-12。本文件只做研究与文档，未安装、未运行任一外部产品，未修改实现。
> 社区材料（B站/抖音）**只当线索**：视频标题与简介不等于已验证功能；下面逐条用官方文档/源码复核。
> 本文件测试数字为0.1.9-3历史快照；后续独立审查确认的迁移兼容绕过、上游错误响应与焦点缺陷及整改，参见 `19-independent-integration-review.md`。不能用本文件历史全绿覆盖后续发现。

## 0. 结论（先看这六条）

1. **三者不在同一层。** T3 Code 是“已有 CLI 智能体的控制面”，Orca 是“跑 CLI 智能体的 ADE（工作台）”，Antumi 同时有“模型服务商直连 API”和“CLI 智能体”两层。把它们都当成“模型 API 管理器”会设计错。
2. **Agker 本轮的实施重点是网关/代理**（OpenAI Chat / Responses / Anthropic 上游 + Claude/Codex CLI 路由），不是完整产品的唯一定位，也不是独有性结论。T3/Orca 强调使用已有 CLI/订阅；Antumi 同样管理兼容 API 服务商。因此可借鉴的是**每实例凭据与路由的产品化**，同时保留完整工作台对齐目标，不照搬不适用的运行时。
3. **社区说的 Orca“5 大编排模式”和 T3“缓存节省 81%”不是官方事实。** 官方分别只证明“编排原语”“缓存命中率可统计”。可以按能力拆开实现，但不能按标题造 5 个开关或引用 81% 这个数字。
4. **本轮可立即做（且多数已在做）**：服务商实例 CRUD + 脱敏、按实例发现模型 + 手填兜底、每 Agent 路由持久化 + 上游兼容校验、导航/上下文/工作内容三区分隔 + 可调上下文栏。验收见 §4.1。
5. **应延后**：worktree 并行隔离、手机配对与审批、Bot 模板/记忆、多 Agent DAG 编排、用量/额度/换号、渠道接入、远程主机、行级 diff 评审。它们都真，但依赖 git 写操作、设备身份/推送、或真实供应商凭据，先补地基再上。见 §4.2。
6. **工程验证边界（必须写清）**：模型路由存储、catalog、RPC 和运行接线均已合入。主线最终核实 Rust 194 项与 strict Clippy 通过；源码及 `0.1.9-3` 包内二进制/前端的完整串行 Chromium 门禁均 exit 0，模型路由 81/81。只证明 fixture CLI + 本地假供应商的完整路由链，不代表真实模型推理。新包已上传并预检可升级，NAS 仍运行 `0.1.9-2`，未完成新版签名确认安装。详见 `docs/17-acceptance-report.md`。

## 1. 证据与方法

### 1.1 对象与快照

| 对象 | 本次依据 | 版本/快照 |
|---|---|---|
| T3 Code | 官方文档 `t3.codes/docs`（多个页面）+ 主工作流已恢复的 T3 调研结果（官方 GitHub 文档与 `ProviderAdapter.ts` 源） | main 树快照 `54795a9af05d5ac01742f124503e6d0e29efd837`；文档可能随 main 变化 |
| Orca | 官方 `orca.dev` 首页、`orca.dev/docs` 各页（`/docs/raw/...` 干净 Markdown）、`github.com/stablyai/orca` | 文档 sitemap `lastmod` 2026-12-12 |
| Antumi | 本地 fork `antumi-fork`（README/GETTING-STARTED/ARCHITECTURE + `packages/core`、`packages/protocol` 源码） | `1b4869d0ff76986b16ee40c89d2fd1d0778d7a42`，版本 `0.23.1-beta.2` |
| Agker | 本地 `docs/07,09,10,11,12,13,14` + `crates/agker-web/src/main.rs`、`crates/agker-store/src/model_routing.rs`、`crates/agker-proxy/src/catalog.rs`、`dist/lib/model-manager.js`、`dist/lib/panel-resize.js` | 本地工作区，阅读时间 2026-12-12 23:3x |

### 1.2 置信度口径

- **A**：官方文档或源码直接写明（本次实际 fetch/读取）。
- **B**：官方文档支持该能力，但具体交互/端到端未由本次实测。
- **C**：只有社区标题/简介等二手线索，未用主源证实到该细节。
- **D**：本次未获取到内容。

### 1.3 层位辨析（防止混淆）

| | 运行什么 | “模型”指什么 | 是否模型 API 网关 |
|---|---|---|---|
| T3 Code | 驱动已装的 Claude Code/Codex/Antigravity/OpenCode 等 CLI；服务端在放代码的机器上 | provider **实例**（CLI 登录或 API key）；另有独立“文本生成模型”用于标题/提交/PR 文案 | 否。明确“不转售 token”，代码与提示直达所选供应方 |
| Orca | 任意 CLI agent；桌面/远程服务器/云 VM 上跑 | 你自带的 CLI 订阅与账号；worker 启动时可按 agent 指定 model/effort（受该 agent 支持） | 否。是 ADE，不是 provider catalog |
| Antumi | CLI 智能体 + **模型服务商**（anthropic/openai/gemini 端点） | `ModelProviderStore` 的 provider 实例（preset/endpoint/model/密钥引用），以及每个智能体绑定的 `modelProvider`+`model` | 间接有：可管理第三方兼容端点并给 Agent 使用 |
| Agker | 自有代理转发上游 + Claude/Codex CLI | `provider.save/list/models` 的**上游 API 连接实例**；`agentModels` 的 Agent→provider/model 路由 | **是**（这是它的主场） |

> 结论：T3/Orca 的“模型选择”主要落在**线程/worker 层**，不是“全局 Agent 人设表”；Antumi 最接近 Agker 想要的“实例 + 每 Agent 绑定”；Agker 还要额外承担协议转码与网关职责。

## 2. 三产品矩阵

| 维度 | T3 Code | Orca | Antumi（本地 fork） |
|---|---|---|---|
| 产品层位 | 编码智能体控制面（desktop/web/mobile 客户端 + Host） | 开源 ADE/工作台；MIT；桌面 + 手机 + 远程 | 智能体值班桌面/手机应用（CLI + 模型服务商） |
| 执行单位 | Thread；可选 New worktree | Worktree/Workspace；下挂 agent tab | 任务/会话；每任务一个 worktree；智能体常驻会话 |
| 模型/凭据层 | Provider **实例**为边界；session/catalog/credentials 属实例；CLI 登录与 API key 并存，能力不同 | CLI 自带订阅/账号；账号热切换；无统一 provider catalog | Provider 实例（preset + anthropic/openai/gemini 端点）；密钥存 credential store（`keyRef`），设置文件不含密钥 |
| 模型发现 | 运行时相关：agent 自报、bundled manifest、手工补充；“Default”是 sentinel 不能当模型 ID | 主要由各 CLI/账号自身提供；按账号看用量与额度 | `fetchProviderModels()` 调 `/models`（anthropic/openai/gemini），`probeModelProvider()` 探活；失败可手填/导入 |
| 路由/持久化 | 线程持久选择；运行中换模型下一 turn 生效；子任务可指定 provider/model；运行快照 | Bot 保存 agent/model/reasoning；worker-start 可 `--model/--effort`（仅本次启动） | AgentProfile 存 `model`/`modelProvider`/`effort`；任务/讨论成员可各自指定；会话创建时带上 |
| 隔离 | Git worktree（每任务可选） | Git worktree（每任务/工作区），并行安全 | 每任务 worktree；委派可 `workspace:'worktree'`；分支 `antumi/<id>` |
| 多智能体编排 | 原生/委派子智能体；Labs Workflows（多阶段 TS、审批、webhook） | Orchestration：Run/Task/Dispatch/worker/message/**decision gate**；可嵌套 worker（默认深度 4）；实验性 | 委派/团队/群聊；只读协调者；并发上限 10；可打断纠偏；结果回主会话 |
| 评审 | Turn diff、行内评论、PR review guide | Diff viewer、行内批注、AI/human attribution、PR | 检查器 diff（并排/统一）、按行评论、PR 合并 |
| 手机 | iOS/Android 客户端；推送含“需要你批准/输入”；Live Activities | iOS/Android；Needs you 收集工具审批/访问请求；推送 | Android/鸿蒙；可回答确认/派活；个人微信远程 |
| 远程 | Host/Environment + 客户端；T3 Connect/SSH；多路由/linked environments | Remote Orca Server / SSH / 每工作区云 VM | 后端可挪到 WSL/Linux 服务器；Tailscale/自有服务器；端到端加密 |
| 用量/额度 | Token/成本/**缓存命中率**/池化订阅额度/重置积分 | Usage & Accounts：各 agent 限额外、重置倒计时、无登出换号、重置积分 | token/cache read/cache write/cost 计量；额度告警；额度用完自动换号；用量统计 |
| 自动化 | scheduled tasks、Workflows、webhook | Automations（cron/RRULE）、Bot Schedules & Triggers | 定时/例程/Cron；额度恢复后或到点预约 |
| 连接器 | Outside agents via MCP、guest links、prompt links | Slack/Linear/GitHub/Gmail/Calendar/Sentry/Vercel/Notion/Webhook | Slack/飞书/Lark/钉钉/企业微信；GitHub/Linear 类事项来源 |
| 扩展 | MCP/技能、自定义前端、CLI | CLI、插件、skills、MCP、computer-use | Plugin SDK、MCP、技能库、508 请求/71 通知（RPC 量级） |
| 许可 | 开源（README 声明；未逐条核许可证） | **MIT**（README/About 明示） | 本地 fork（许可见仓库 `LICENSE`，本轮未核） |

## 3. 社区候选逐条核实

> 说明：B站只读到标题/简介/试看，未完整观看；抖音搜索落到验证码中间页，未取正文。以下“社区信号”栏按原样记录，不作事实。

| # | 平台/ID/日期 | 社区信号（标题/简介） | 主源核实 | 置信度 | 判定 |
|---|---|---|---|---|---|
| 1 | B站 BV1TWC3zBEdA / 2026-12-06 | Orca：worktree 并行 + 5 大编排模式（Handoff/Parallel/Loop/Delegate/Review）+ Bot 模板 + 手机远程审批 | `docs/model/worktrees`、`docs/first-session` 证 worktree 并行；`docs/cli/orchestration` 证 Run/Task/Dispatch/gate；`docs` 证 24 Bot 模板；`docs/mobile` 证 Needs you 审批/推送 | A（各项底层）/ B（“5 模式”整体） | **拆分成立，标签不成立**：五项分别对应 handoff（Reassign/Hand over）、parallel（worktree）、loop（automation）、delegate（worker-start）、review（diff）；官方无“5 模式选择器” |
| 2 | B站 BV1Py1uzPECY | Orca Bots | `docs/bots`：bot = 名称/目的/记忆/自动化；Slack/GitHub/Linear 触发；24 模板 | A | 真实 |
| 3 | B站 BV1ex1pzXEyn | Orca 手机远程 | `docs/mobile`：监测/回复/终端输入/文件/源码管理/账号；Needs you 审批 | A | 真实（Beta） |
| 4 | B站 BV1C81cz6Ed9 / 2026-11-24 | T3 Code：统一收纳 Claude/Codex/Antigravity/Grok/Pi、多模型同项目、代码隔离、手机任务 | `t3.codes/docs` 核心概念与 Provider 列表；`mobile-notifications`；worktree 见核心概念 | A | 真实；注意是“按 thread/实例”而非全局模型表 |
| 5 | B站 BV1V2kZzLEmZ | T3 Code：缓存节省 81%（仅标题） | `t3.codes/docs/usage` 证“track … **cache hit rates**”；无 81% 数据 | C（81% 未证） | **不得引用 81%**；只能写“可统计缓存命中率” |
| 6 | B站 BV1tgyezzEiB | T3 Code：跨主机 | 核心概念 Host/Environment vs Clients；`Remote access` 多路由/linked environments | B | 支持“跨主机控制/连接环境”；不等于“同一会话跨主机执行” |
| 7 | 抖音 search/T3 Code | 实际到验证码中间页，无正文 | 未绕过 | D | **未获取，不作结论** |

补充：主工作流已用真实浏览器读到的 T3 简介另提到“统一收纳、多模型同项目、代码隔离、手机任务”，与 #4 同源，已核实到文档层；T3 token/cache 监控成立（`usage` 页），但**缓存节省比例不成立**。

## 4. Agker 功能候选与决策

### 4.1 立即做（implement-now）

> 这些是三产品共同底座，也是 `docs/14` 已定合同；当前代码已大面积落地，缺的是**构建/测试闭环**而非新功能。

| 功能 | 主源证据（可借鉴点） | Agker 现状（可核对） | 最小验收 |
|---|---|---|---|
| **服务商实例 CRUD + 脱敏 + 删除保护** | T3“Route by **instance**, not driver kind”，凭据/目录/会话属实例；Antumi `Saved` 用 `keyRef`，设置文件不存密钥 | `main.rs:836-906` 已分派 `provider.list/save/delete/models`；`model_routing.rs`（23:39 落地，15 个测试）有 `ProviderSave/ProviderDto(has_key)/save/list/delete`；`dist/lib/model-manager.js:408/445` | 建两个服务商→刷新仍在；列表只回 `hasKey` 不回密钥；空 key 更新保留旧值；被路由引用的删除被拒；禁用实例列模报安全错误 |
| **按实例发现模型 + 手填兜底 + 失败隔离** | T3 运行时发现 + 手工 unlisted + “Default 不是模型 ID”；Antumi `/models` + probe + 失败项隔离 | `catalog.rs`（699 行，含测试）实现 `discover_models`；`main.rs:846-862` 取密钥后调用；`model-manager.js` 手填与安全错误清洗 | mock 返回 200 列表 / 401 / 超时 / 超大 body / 重定向；单实例失败只影响该实例；手填 ID 可保存并用于会话；重定向不带认证头 |
| **每 Agent 路由持久化 + 上游兼容闸 + 运行快照** | T3 线程持久选择 + 运行快照 + 委派可指定 provider/model；Antumi `AgentProfileFields.model/modelProvider`（protocol:40-42）与 `agent-profile-service.ts:207` | `main.rs:690-691` 运行前取 `get_agent_model_route` + secret；`agentModels.get/set`；保存时校验 `agent_supports_upstream`；Gemini 第三方路由未支持时禁用 | 两 Agent 分别绑不同 provider/model→刷新保留；chat/task/squad 均走对应路由且不串 key；改上游导致既有路由不兼容时要求先清；Gemini 路由显示禁用原因 |
| **三区布局 + 可调上下文栏（非任意分屏）** | Orca 首页 “Split Anything：agents/terminals/browsers/diffs side by side”；T3 左中右分区 | `docs/11` 落地“导航/上下文/主内容”三段；`dist/lib/panel-resize.js` + `tests/panel-resize.mjs`（主线报 15 项 Chromium 检查 PASS，本文件未复跑） | 指针拖动与键盘调宽；localStorage 恢复；手机折叠；不横向溢出；**明确不是任意拖拽分屏** |
| **路由来源/优先级对用户可见 + 安全错误** | T3 区分订阅/API/兼容端点能力；Antumi probe 逐项 ✓ | `main.rs:843-845` 返回 `provider.routingStatus` 的 `precedence:[environment,explicit,agent,legacy,native]`；`model-manager.js` `safeError` 脱敏 | 页面能解释“为何用这个路由”；单个坏实例不拖垮全局；错误文案不含密钥 |

### 4.2 延后（defer，先补地基）

| 功能 | 主源证据 | Agker 现状 | 延后原因 | 首个验收门槛 |
|---|---|---|---|---|
| **worktree 并行隔离** | 三产品都真（T3 核心概念；Orca worktrees；Antumi ARCHITECTURE §3/§94-107） | `docs/12` §7#10：仅只读 `git.status/diff/log`，无 stage/commit/worktree | 需 git 写操作、worktree 生命周期、清理与路径隔离 | 同仓库两 worktree 并行互不覆盖；删除保留未合并分支；越界路径拒绝 |
| **手机配对 + 审批/回复** | T3 `mobile-notifications`（需要批准/输入）；Orca `docs/mobile` Needs you；Antumi 手机回答确认 | `docs/12` §7#14；`docs/07` X01：无配对/设备凭据/中转 | 设备身份、TLS/中转、推送、吊销、审批一次性语义 | 配对/吊销/离线重连；审批只执行一次；跨主机不越权；未知方法不越权 |
| **Bot 模板 + 记忆** | Orca 24 模板 + `SOUL.md/MEMORY.md`；Antumi 智能体模板 + 记忆 | 无（`docs/12` §7#9 团队仅顺序） | 要先有 Agent 配置/记忆存储/权限边界 | 模板生成智能体；记忆可查改清空；导入不携带密钥 |
| **多 Agent DAG/worker 契约** | Orca orchestration（Task/Dispatch/`worker_done`/gate）；T3 subagents；Antumi 委派/团队 | `docs/12` §7#9：只有顺序回复与 `squads.list/create`；`docs/10` 有任务状态机 | 需任务 DAG、消息幂等、完成归属、并发控制 | 一个任务拆多 worker；`worker_done` 只一次；gate 首个决议生效；重复完成不串任务 |
| **用量/token/cache/cost + 换号** | T3 `usage`（token/cache/cost/额度/重置积分）；Orca Usage & Accounts；Antumi `model-metering.ts`（cache read/write）+ 自动换号 | `docs/12` §7#8；`docs/07` M04：无用量事件/统计/额度 | 依赖真实供应商用量与账号，且不可伪造 | fixture 账本确定性；按模型分 tokens/cache/cost；真实额度标“未接”；换号不泄漏旧 key |
| **渠道接入（Slack/飞书/钉钉/企微）** | Antumi `channel-*.ts`；Orca connectors；T3 outside agents/MCP | `docs/12` §7#14；`docs/07` X02：无 | 需每平台签名/重试/幂等/白名单/信任模型 | 每平台独立凭据；重放幂等；默认只读；任务回报归属正确 |
| **远程主机/多环境** | Orca Remote Server/SSH/云 VM；T3 Host/Environment + Connect；Antumi 远程后端 | `docs/07` X01 附近；当前无 | 需 host 身份、路径映射、隧道与授权 | SSH/远程 agent 可跑；路径映射正确；断线可恢复；不发密钥到免费代理 |
| **行级 diff 评审/批注** | Orca annotate-ai-diff/attribution；T3 turn diff + inline comments；Antumi split diff + 按行评论 | `docs/11` 明确“富 diff、真实工具审批”未对齐；`docs/12` 仅只读 git | 依赖 git 写与 diff 渲染，先读后写 | 只读 diff 可按行批注；批量发回 Agent；不改文件；大 diff 不卡 |

## 5. 验收与当前风险

1. **Rust构建/单测/静态检查**：主线核实 194 项 Rust tests、strict Clippy 通过；本次独立复核阶段又执行 `scripts/verify.sh`，格式、Clippy、workspace tests、JS/内联脚本、包检查器负例及 shell 语法均 exit 0。
2. **专项覆盖已验收**：模型路由 E2E 覆盖真实 Chromium+Rust gateway、服务商发现、密钥隔离、Agent 路由、重启持久化、token 拒绝及本地假上游的执行路径。源码与最终 `0.1.9-3` 包内前端/二进制的统一门禁均 exit 0，路由 81/81；日志与模拟范围见 `docs/17`。独立双审仍可提出门禁未覆盖的缺陷，不把已有全绿作为免审依据。
3. **只读真值边界**：`docs/14` 要求“只运行 fixture 不称真实模型可用”；手机/远程/用量都必须区分“接口通”与“真实供应商通”。
4. **不要夸大的能力**：不要把 Orca 的“5 模式”实现成五个开关；不要把“缓存命中率”写成“节省 81%”；不要把 T3 “跨主机连接”写成“跨主机执行同一会话”。
5. **可直接引用的 Agker 证据位置**：`docs/14-remediation-contract.md`（RPC 合同）、`docs/10`（会话/任务状态机）、`docs/11`（三区 UI）、`docs/12` §6/§7（缺失盘点）、`docs/07` M01-M04/X01-X02、`crates/agker-web/src/main.rs:836-906`、`crates/agker-store/src/model_routing.rs`、`crates/agker-proxy/src/catalog.rs`、`dist/lib/model-manager.js`、`dist/lib/panel-resize.js`。

## 6. 未获取与不确定

- 抖音 `search/T3 Code`：实际落到验证码中间页，**无正文**，未绕过。
- B站：仅标题/简介/试看，**未完整观看**；主工作流另读的 BV1C81cz6Ed9 同样只是简介级。
- “Orca 5 大编排模式”是创作者归纳，官方文档没有该命名或统一模式选择器。
- “T3 缓存节省 81%”只有标题，无数据来源；官方仅证“可统计缓存命中率”。
- T3 “跨主机”在官方文档层面是 Host/Environment 与远程连接/多路由，**未证**“同一会话跨主机执行”。
- 三产品手机端“审批动作”均读到文档级描述；本次未在真机执行审批。
- Antumi/T3/Orca 的许可证、版本行为以各自仓库当前状态为准，本文件只记录已读到的声明。

## 7. 来源清单

**Orca（官方）**
- https://orca.dev/ ；https://github.com/stablyai/orca
- https://orca.dev/docs ；https://orca.dev/docs/llms.txt
- https://orca.dev/docs/raw/cli/orchestration
- https://orca.dev/docs/raw/mobile
- https://orca.dev/docs/raw/bots
- https://orca.dev/docs/raw/model/worktrees

**T3 Code（官方）**
- https://t3.codes/docs
- https://t3.codes/docs/mobile-notifications
- https://t3.codes/docs/usage
- https://t3.codes/docs/permission-modes
- 主工作流恢复结果（journal `result` 条目）所列官方 GitHub 文档与 `ProviderAdapter.ts`（快照 `54795a9a…`）

**Antumi（本地只读）**
- `../antumi-reference/README.md`、`docs/GETTING-STARTED.md`、`docs/ARCHITECTURE.md`
- `packages/core/src/model-providers.ts`、`model-provider-models.ts`、`model-provider-probe.ts`、`agent-profile-service.ts`、`model-metering.ts`
- `packages/protocol/src/agent-profile.ts`、`task-call.ts`
- 提交 `1b4869d0ff76986b16ee40c89d2fd1d0778d7a42`

**Agker（本地）**
- `docs/07-full-parity-baseline.md`、`docs/10-persistent-sessions-task-workflow.md`、`docs/11-ui-parity-remediation.md`、`docs/12-backend-parity-remediation.md`、`docs/14-remediation-contract.md`
- `crates/agker-web/src/main.rs`、`crates/agker-store/src/model_routing.rs`、`crates/agker-proxy/src/catalog.rs`、`dist/lib/model-manager.js`、`dist/lib/panel-resize.js`、`tests/panel-resize.mjs`
