> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 13 · 框架与运行时架构量化审计 / 整改

> 审计对象：Agker workspace 6 个 crate；只读对照 `antumi-fork/packages/{protocol,core,daemon,desktop,web,plugin-sdk,dsh-runtime,mobile}`。
> 本文是**可复跑的审计记录与阶段整改说明**，不是全量对齐声明。所有数字由 `scripts/framework-inventory.py` 在当前工作树生成；命令与退出码见第 6 节。
> 口径：**已验证** = 本轮实际执行且退出码为 0；**未验证** = 只读代码或未执行。两者不混写。

## 0. 结论（按影响排序）

1. **Agker 没有独立 daemon 进程，因此不具备“独立 daemon 重接管”。**
   `agker-agentd` 是链接进 `agker` 二进制的库；子进程用 `spawn_piped` 创建并设置 `kill_on_drop(true)`（`crates/agker-agentd/src/lib.rs:55`）。
   本次新增的 `Supervisor` 只是**进程内**有界进程管理，不是可脱离网关存活、可重连、可恢复 PTY 的 session host。
   网关重启后没有接管既有 Agent 进程的路径；`kill_on_drop` 也不保证网关被 SIGKILL 时清掉后代。现有恢复只能把任务标记为中断并要求重新审批（`crates/agker-web/src/main.rs:63-69`）。包内强制中断测试同时杀掉测试进程组，验证的是状态落账，**不是** daemon 重接管或崩溃后的孤儿清理。
2. **契约层仍是手写 JSON + 字符串方法名，缺原版 zod 级别的逐方法参数/结果校验与统一错误模型。**
   原版 `packages/protocol/src/rpc.ts:74` 为 `PROTOCOL_VERSION = 20`，`:1633` 的 `rpcSchemas` 为每个方法绑定 params/result schema，`:1648-1656` 定义统一错误码。
   Agker `PROTOCOL_VERSION = 1`（`crates/agker-protocol/src/lib.rs:7`）；60 个分派候选里只有 6 个常量进入 `methods.rs` 注册表，其余仍是 `if method == "..."` 或 `match method` 字面量，参数由各 handler 手工读取。
3. **打包升级存在具体的数据与缓存风险，本轮已修复。**
   修复前：直接从 `fpk/src` 暂存目录打包会把旧 `server/dist` 与开发证书带进包；前端 5 个模块内联 `?v=` 硬编码，升级后浏览器可能继续用旧 JS；升级前没有数据库副本；`AGKER_NODE_TARBALL` 只装 `node.tar.gz` 却仍导出 `AGKER_NODE=.../node/bin/node`；`upgrade_callback` 用向导端口覆盖已保存端口；PID 文件可能指向被复用的无关进程。
   修复后：隔离暂存、递归资源戳、升级前停锁备份、端口保留、PID/exe/`AGKER_HOME` 三重身份校验、扁平/嵌套数据目录冲突拒绝。
4. **存储迁移没有可判定的 schema 版本，也不是原版迁移体系。**
   原版 `core/src/task-store.ts:819-841` 用 `PRAGMA journal_mode = WAL` + `PRAGMA user_version` + 有序 `MIGRATIONS` 逐条事务推进，并在版本 50/51 做专门处置。
   Agker `crates/agker-store/src/lib.rs:146-167` 只有 `busy_timeout(5s)`、`foreign_keys=ON`、`CREATE TABLE IF NOT EXISTS` 与 `ensure_column`；没有 `user_version`、没有 WAL 设置、没有迁移序号。当前 16 张表。
5. **运行时健壮性只有零散日志，没有统一 tracing、优雅停机或指标。**
   `crates/agker-web/src/main.rs:92-102` 直接 `axum::serve(...).await`；`/health` 返回常量（`:149`）；`eprintln!/println!` 分散在启动与代理错误处。原版 core 有集中 `shutdown()`（`core/src/main.ts:1565-1634`）按依赖顺序关闭数十个服务。

## 1. 量化基线

### 1.1 源码规模（脚本生成，`scripts/.runs/inventory.txt`）

| 项目 | 模块 | 文件数 | 源码行数 | 其中测试命名文件 | 最大文件 |
| --- | --- | ---: | ---: | ---: | --- |
| Antumi | protocol | 248 | 23,692 | 90 | `rpc.ts` 1,697 |
| Antumi | core | 850 | 169,708 | 354 | `conversation-service.ts` 4,358 |
| Antumi | daemon | 17 | 1,854 | 7 | `session-host.test.ts` 486 |
| Antumi | desktop | 1,183 | 164,003 | 410 | `shared/messages.ts` 16,250 |
| Agker | agker-protocol | 3 | 89 | 0 | `workspace.rs` 53 |
| Agker | agker-store | 9 | 3,736 | 2 | `task_workflow.rs` 1,214 |
| Agker | agker-web | 4 | 3,321 | 1 | `main.rs` 1,561 |
| Agker | agker-agents | 5 | 2,533 | 0 | `turn.rs` 869 |
| Agker | agker-agentd | 3 | 1,011 | 0（同文件内测试） | `supervisor.rs` 581 |
| Agker | agker-proxy | 8 | 1,568 | 0 | `translate.rs` 541 |

说明：行数与文件数是**结构规模**，不是功能完成率；测试文件命名统计只作趋势，`agker-agentd` 的测试与实现同文件。

### 1.2 RPC 注册表（按原版 `rpc.ts` 单独解析）

| 项 | 数量 | 命名域 | 证据 |
| --- | ---: | ---: | --- |
| 原版请求方法 `rpcMethods` | **508** | **53** | `packages/protocol/src/rpc.ts`，脚本按 `export const rpcMethods = {` 区块逐行解析 |
| 原版通知 `rpcNotifications` | **71** | **39** | 同文件 `export const rpcNotifications = {` 区块 |
| 原版 `rpc.ts` SHA256 | — | — | `f810b8d31005580ea2296b7cd27790707b69fb08d88f61d8c33b54d762fe045b` |
| Agker 分派候选 | **60** | — | `framework-inventory.py`：注册表常量 + `if method ==` + `match method` 动作块 + `matches!(method, ...)` 动作块 |
| Agker 注册表常量 | **6** | — | `crates/agker-protocol/src/methods.rs:4-10` |

要求：**508 不是必须全部照搬的功能完成率分母**；但请求与通知必须分开统计，且“名称交集”不等于契约兼容。60 个分派候选也不等于 60 个已验收能力。

## 2. 分维度审计

### 2.1 进程与生命周期

| 项 | 原版证据 | Agker 现状 | 差距 | 整改 | 验收 |
| --- | --- | --- | --- | --- | --- |
| core/daemon 分离 | `daemon/src/main.ts:19-37` 独立进程、独立 socket、独立版本；`core/src/daemon-client.ts:32-134` 永久重连 | 单二进制；`agentd` 是库；`main.rs:80-102` 一个进程持有 store/proxy/commands | **高** | P0：拆分 `agker-agentd` 为可执行文件 + 本机 socket；网关只持有客户端 | 杀网关后 Agent 存活；重启后 `attach` 回放 |
| PTY session-host | `daemon/src/session-host.ts:76-263`；`pty-session.ts`；`attach/resize/write/kill/retire` | 无 PTY、无 attach/resize；只有 pipe | **高** | P1：portable-pty 独立 daemon；先做 PTY attach/回放 | 交互 shell、中文输入、resize |
| 端口归属 | `daemon/src/session-ports.ts:9-36`、`process-lineage.ts:9-28` 按进程树与 owner 判定 | `ports.list` 读监听端口；无进程树归属 | **中** | P1：用 `/proc` 父子关系 + owner env 绑定会话 | 不能停止无关进程 |
| 进程谱系 | `rootOf/runsUnder` 防 Windows PID 复用 | 仅有 PID；`kill_group` 发 `-pid` | **中** | P0：启动时间 + exe + 父链校验；Supervisor 已按组 kill | 复用 PID 不误杀 |
| 重启恢复 | core 可重启；daemon 保留会话；`retireOldDaemon` 只替换空闲 daemon（`backend-lifecycle.ts:112-126`） | 网关重启即中断；子进程消失；只能重做/重批 | **高** | P0：daemon 独立后再谈重接管；当前不粉饰 | 包内强制中断测试已证明“准确落账”，不是重接管 |

**Supervisor 本轮实现的事实边界**：任务 ID、argv、状态（running/exited/failed/killed）、退出码、启动/结束时间、stdout/stderr 尾部（默认 64 KiB/流）、并发上限默认 16、历史 128；`list/get/kill/shutdown`。`kill` 对已结束记录幂等；exec 失败也保留可查询记录；drop 时向进程组发信号。它未接入 `agker-web`，没有网络或远端执行入口。

### 2.2 契约层

| 项 | 原版证据 | Agker 现状 | 差距 | 整改 | 验收 |
| --- | --- | --- | --- | --- | --- |
| 参数校验 | `rpcSchemas[method].params.parse`（`core/src/rpc-server.ts:104`） | 每个 handler 手写 `field/optional`；缺统一 missing/type/长度错误 | **高** | 建 `MethodSpec { name, params: fn(&Value), result: fn(&Value) }` 表；逐方法补 typed struct + serde 测试 | 错类型/缺参/越界返回 `-32602`，不进入副作用 |
| 结果校验 | zod result schema；`RpcResult` 类型（`rpc.ts:1621-1638`） | 直接 `json!` 返回；无 schema | **高** | 同上；先对 P0 方法加结果断言 | 前端夹具逐项校验 |
| 版本/能力 | `PROTOCOL_VERSION=20`；`CORE_FEATURES` 清单 | `PROTOCOL_VERSION=1`；无 `features` | **高** | 增加 `features` 数组与版本协商；不兼容变更升级 | 旧前端收到明确降级错误 |
| 错误模型 | `RPC_ERROR` 稳定码 + `data.reason`（`rpc.ts:1648-1656`） | 混用 `-32010`、`-32601`、`-32603`，reason 是自由文本 | **中** | 建错误枚举并映射；禁止把内部 SQL/路径写进 message | 错误码表回归 |
| 代码生成 | 原版手写 zod 单一事实来源；`rpcSchemas` 泛型视图 | 无代码生成；`Cargo.lock` 无 `schemars/ts-rs/typeshare`，不能新增联网依赖 | **中** | 不引入新依赖：先建单一方法表 + fixture 回放；如需生成 TS，单独评审依赖 | `cargo test` 校验表完整；未知方法 `-32601` |

**迁移成本判断**：508 个请求方法不能靠逐条抄写一次性完成。Agker 的 60 个候选包括自有方法，不能除以 508 当作名称覆盖率；其中 6 个有注册表常量，尚无统一的逐方法参数/结果 schema。建议 P0 先覆盖前端实际调用与访问边界相关方法，再按域迁移；不要用“空成功”抹平 unknown-method。

### 2.3 模块边界

`cargo tree --workspace --depth 1`（完整输出在 `scripts/.runs/cargo-tree.txt`）：

- `agker-protocol` 是叶子，只依赖 `serde`。
- `agker-agentd` → protocol、tokio、uuid、libc。
- `agker-agents` → agentd、reqwest、serde、sha2、tokio。
- `agker-store` → protocol、rusqlite、serde、uuid。
- `agker-proxy` 独立（axum/reqwest/futures）。
- `agker-web` → 上述 5 个 + axum/tower-http/uuid。

结论：**无循环依赖**；但 `agker-web` 是组合根兼上帝模块，`main.rs` 1,561 行同时做启动、RPC 分派、Agent 安装、代理、`/session`、`/health`。`conversation_runtime.rs` 783 行、`workspace.rs` 527 行。整改：P1 把 RPC 注册/分派抽成 `rpc/` 子模块，`main.rs` 只保留装配与生命周期；`agker-agents` 对 `agentd` 的依赖应改为接口/客户端，避免 agentd 被链接进每个调用方。

### 2.4 存储与迁移

| 项 | 原版证据 | Agker 现状 | 差距 | 整改 | 验收 |
| --- | --- | --- | --- | --- | --- |
| schema 版本 | `task-store.ts:825-841` `user_version` + `MIGRATIONS` | 无 `user_version`；`CREATE TABLE IF NOT EXISTS` + `ensure_column` | **高** | 建 `PRAGMA user_version` 与有序迁移表；先在测试库演练 | 旧库升级、二次启动幂等 |
| WAL | `task-store.ts:819` `journal_mode=WAL`；`conversation-store.ts:102` | 未设置 WAL | **中** | 打开时 `journal_mode=WAL`，保留 `busy_timeout` | 并发读写不 `database is locked` |
| 事务 | 原版按 store 事务组合 | 已用 `Immediate` 事务（`task_workflow.rs:304`、`conversation.rs:164` 等） | **低** | 保持；补“迁移中途失败回滚”测试 | 注入错误后库不变 |
| 表覆盖 | 原版 task/conversation/run/usage 等大量实体 | 16 张表；缺 stages、附件、usage 等 | **高** | 按 D01/D02/D05 逐域补，不靠加列 | 逐字段/对象数比对 |

### 2.5 运行时健壮性

| 项 | 原版 | Agker | 差距 | 整改 |
| --- | --- | --- | --- | --- |
| 日志/追踪 | 结构化日志分散但有统一前缀；错误带上下文 | `println!/eprintln!`，无 tracing、无请求 ID | **中** | 引入已锁定的 `tracing`（若 `Cargo.lock` 无则列为 P1 依赖评审，不擅自加） |
| 健康检查 | `/health` + core/daemon 状态 | `/health` 只回 `ok:true` 与协议号（`main.rs:149-157`） | **中** | 加 store 可用、daemon 可达、活动回合数；失败返回 503 |
| 优雅停机 | `shutdown()` 顺序关闭服务（`core/src/main.ts:1565-1634`） | 直接 `axum::serve().await`；无 SIGTERM 处理 | **高** | P0：`with_graceful_shutdown`；停接新活、等回合、Supervisor.shutdown、释放锁 |
| 资源上限 | 输出缓冲有界、会话输出 offset | `CommandManager` 64 任务/256 KiB；`Supervisor` 16/128/64 KiB；`chat.send` prompt 1 MiB；`/rpc` 用 `unbounded_channel`（`main.rs:218`） | **中** | `unbounded` 改有界 + 背压；补全局回合上限 |
| 错误分类 | `Rejection` 稳定 reason | 字符串错误、错误码不统一 | **中** | 建错误枚举；禁止回显内部路径 |

### 2.6 打包与升级

| 项 | 原版/现状 | 差距 | 本轮整改 | 验收 |
| --- | --- | --- | --- | --- |
| 暂存隔离 | 旧脚本 `rm -rf fpk/src/app/server` 后复制，源树易残留旧 dist/二进制 | **高** | `fpk/build.sh` 改为 `mktemp` 隔离目录；只复制白名单 `cmd/config/wizard/manifest/ICON/app/ui` | 包内无 `devcert`、无旧 server 文件 |
| 版本戳 | manifest 改版本，但 `server/dist` 内联 `?v=2026...` 不随版本变 | **高** | `fpk/stamp-assets.py` 计算全 dist 内容摘要，写入 HTML/JS/CSS 与 `ASSET_STAMP`、`build-info.json`、`VERSION` | `package-check.py` 校验每个本地资源都是当前戳 |
| 数据保留 | `upgrade_init` 原为空；升级直接覆盖应用文件 | **高** | 停止实例（身份校验）后，用 `.gateway.lock` 排他，复制 `agker.db` + `-wal/-shm/-journal` 与端口到 `upgrade-backups/pre-upgrade-*`；不自动回滚 schema | 隔离生命周期测试验证副本含旧数据 |
| 数据目录 | `data/` 固定；旧手工部署可能在 `var/` 根 | **中** | 若 `var/agker.db` 存在则原地继续用，绝不搬迁；两处同时存在则拒绝启动 | 扁平布局复用测试；冲突拒绝测试 |
| 端口 | `upgrade_callback` 用模板/向导端口覆盖 `port` | **中** | 优先已保存端口，校验 1–65535；写入 `ui/config` 带资源戳 | 测试中旧端口保留 |
| PID 安全 | 只读 PID 文件即 kill | **高** | `/proc/<pid>/exe` 必须等于本包 agker，且 environ 含本实例 `AGKER_HOME`；“已删除”可接受 | 复用 PID 的无关 `sleep` 不被杀 |
| Node 策略 | `AGKER_NODE_TARBALL` 只打 archive 却导出 `node/bin/node`；部分/假 Node 模式可产出坏包 | **高** | 删除三种部分模式；完整内置时实际执行 node/npm 版本校验；`AGKER_SKIP_NODE=1` 明确走 `AGKER_HOME` 托管运行时（下载有 SHASUMS 校验，`AGKER_NODE_DOWNLOAD=0` 可禁网） | 样包构建日志显示策略；包内若含 node 必须三件套可执行 |
| 签名/回滚 | 未签名包只用于本地；无自动回滚 | **中** | 不自动签名、不上传；保留数据库副本供人工恢复。**缺口**：没有应用版本回滚清单 | 文档明确人工恢复步骤 |

### 2.7 测试金字塔

| 层 | 现有 | 覆盖 | 缺口 |
| --- | --- | --- | --- |
| Rust 单测/集成 | 149 项通过（agentd 17、agents 37、proxy 6+17、store 60、web 12，见第 6 节） | 回合、任务状态机、审批、恢复、probe、Supervisor、命令、store 迁移 | 无独立 daemon/PTY；无真实供应商 |
| 进程级 | `tests/restart-recovery.mjs` 3 段 PASS；`tests/task-workflow.mjs` 存在 | 强制中断落账、幂等、重批重跑 | 本轮只跑了 restart-recovery；task-workflow 未跑 |
| 包级 | `scripts/test-package-lifecycle.py` 13 项 PASS；`scripts/test-package-check.py` 9 项 PASS | 安装/启动/停止/升级/数据保留/锁/端口/PID/冲突/卸载保留；包内敏感文件与链接拒绝 | 真实 fnOS 应用中心安装、签名包、回滚未验证 |
| 浏览器 | `tests/task-ui-workflow.mjs`、`conversation-feed.html`、`frontend-message.html` 存在 | 真实按钮、事件恢复、Markdown 安全 | 本轮未执行浏览器测试 |
| 前端语法 | `verify.sh` 18 个 JS + 2 个内联块 | ES module 语法 | 不替代行为测试 |

### 2.8 明确“不该照搬”

| 项 | 理由 |
| --- | --- |
| Electron 主进程/`WebContentsView`/系统文件对话框/角标/壁纸/宠物/语音 | 桌面壳专属，Web 与 fnOS 场景无对应物；照搬只会把 Node 与 Chromium 重新塞回后端 |
| 桌面自动更新器（`AppUpdater`、`installer /S`） | fnOS 由应用中心管理生命周期；自建更新器会绕过包校验与数据备份 |
| Electron renderer 的全量组件树 | 前端可复用交互与视觉结构，但不应复制 Electron IPC；按 RPC 契约重建 |
| mobile/harmony 原生工程 | 单独客户端，不是后端框架；其协议需求应通过 RPC 能力协商表达 |
| dsh-runtime 的进程内策略引擎 | 原版为特定运行时的策略封装；Agker 的等价物应是独立策略模块，不宜原样嵌入网关 |
| 原版 zod 本身 | Rust 侧不引入 Node/zod；用 serde + 方法表实现等价校验，避免 Node 重复实现 |

**保留但不可误删**：Web 文件浏览/上传、终端（未来 PTY）、Git、端口、浏览器通知、插件自绘页——这些不是 Electron 专属。

## 3. 本轮落地整改

### 3.1 `Supervisor`（`crates/agker-agentd/src/supervisor.rs`）

- `SupervisorConfig { max_running: 16, max_history: 128, output_bytes: 64*1024 }`，构造时拒绝 0 或 `history < running`。
- 准入、exec、插入在同一把锁内完成：并发准入不会超卖；快速退出不会与插入竞态。
- 满并发**直接拒绝** `AtCapacity`，无无界等待队列；历史满时只淘汰已结束的最旧记录，全是运行中则拒绝。
- stdout/stderr 各自保留**尾部**字节并记录丢弃字节数（`stdout_dropped/stderr_dropped`），不会因无换行而卡住。
- `kill` 幂等：已结束记录保留；未知 ID 返回 `NotFound`。`shutdown` 停全部并等待回收。
- 进程组：`spawn_piped(spec, managed_group=true)` 才 `process_group(0)`；Supervisor 在取消、正常退出后、drop 时都清理整组，避免后台后代持有管道。
- 未接入网络/RPC；调用方仍需自行决定是否在 `agker-web` 装配。

单测 12 项覆盖：并发上限与槽位复用、8 路同时准入只成功 1 个、双流尾部截断、无换行输出、非零退出码、重复 kill、exec 失败记录、历史淘汰、stdin 关闭、大输出、组清理不影响无关进程、drop 清子进程、`shutdown` 回收、配置上限拒绝。

### 3.2 `scripts/verify.sh`

顺序执行并分别计时：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --offline --locked -- -D warnings`、`cargo test --workspace --offline --locked`、前端 JS 语法、包检查器负例、生命周期脚本 shell 语法。任一步失败仍继续后续步骤，但最终非零退出。不联网、不安装、不启服务、不碰 NAS。

### 3.3 `scripts/package-check.sh`

只读解包到 `mktemp` 目录，两层检查：

- 外层：`manifest`、10 个生命周期脚本可执行、`config/{privilege,resource}`、图标；拒绝绝对路径、`..`、反斜杠、链接/设备、重复项、超大归档。
- 内层：`server/bin/agker` 可执行、`libatomic`、`ui/config`、必需前端文件；拒绝 `.env*`、数据库及 WAL/SHM/journal、会话/凭据/私钥/`.key/.pem/.p12/.pfx/.ccache`、`devcert`、`npm-global`、PID；检测私钥内容。
- 版本：manifest / 文件名 / `VERSION` / `ASSET_STAMP` / `build-info.json` / 二进制 SHA256 六者一致；递归校验所有本地 JS/CSS 引用都是当前资源戳。
- 结束清理临时目录；输出 SHA256；不签名、不上传。

### 3.4 生命周期修复

- `cmd/common`：数据目录位置探测与冲突拒绝；`owned_pid` 三重校验；`stop_app` 只杀确认属于本实例的进程；`upgrade_init` 先停再备份；`backup_upgrade_db` 用与网关相同的 `.gateway.lock` 排他，复制 SQLite 家族；`set_entry` 原子写并保留端口、给 iframe URL 加资源戳。
- `cmd/main`：PID 存活但健康检查失败时拒绝二次启动，提示 restart。
- `cmd/upgrade_callback`：保留已保存端口，校验后同步 `AGKER_PORT`。
- `fpk/build.sh`：隔离暂存、离线 locked 构建、资源戳、完整 Node 校验、拒绝部分 Node 模式、输出到可配置 `DELIVER`、构建后自动跑包检查。
- `fpk/src/manifest`：源版本回到 `0.1.8-1`；构建时由参数写入包内版本。

## 4. 分阶段路线图

### P0（发布阻断，必须先做）

| 项 | 完成定义（可验收） |
| --- | --- |
| agentd 独立进程 + 本机 socket | 杀网关后 Agent 仍运行；新网关 `attach` 回放输出；有强制中断测试 |
| 优雅停机 | SIGTERM 后停止接新活、等待/终止受管进程、释放 `.gateway.lock`、退出码 0 |
| schema 版本与迁移表 | `user_version` 单调递增；旧库升级、二次启动幂等、迁移失败回滚 |
| 方法表 + 参数校验 | 60 个现有候选全部进表；P0 方法有 params/result 断言；未知方法 `-32601` |
| 前端缓存/版本 | 升级后浏览器加载新 `?v=`；包检查器递归戳校验通过 |
| 升级数据安全 | 隔离生命周期测试覆盖停锁备份、端口保留、冲突拒绝；真实 fnOS 安装另记 |

### P1（对齐必做）

| 项 | 完成定义 |
| --- | --- |
| PTY attach/write/resize/kill | 交互程序、中文输入、重连回放 |
| 进程谱系与端口归属 | 会话树 + owner 判定；无关进程不可停 |
| 存储实体补齐 | stages、附件、运行/用量、审计对象逐域迁移 |
| 健康检查与 tracing | `/health` 反映 store/daemon/活动回合；请求 ID 贯穿 |
| 包回滚清单 | 记录可回退版本与数据库备份对应关系；人工恢复演练 |
| 契约迁移 | 按域迁移剩余方法；能力协商与前端夹具回放 |

### P2（后置/需单独授权）

- magpie、来源收件箱、PR、移动端/鸿蒙、插件市场等扩展面；不因后置而宣称删除，也不伪装已支持。
- 真实供应商矩阵、NAS 真机安装/回滚、签名发布。

## 5. 当前明确不具备

- **独立 daemon 重接管**：没有 daemon 进程；网关重启后不接管原 Agent 子进程。`restart-recovery` 只证明任务落账与重新审批，不证明进程存活或孤儿清理。
- **PTY 终端**：只有 pipe；无 write/resize/attach。
- **真实供应商/真实 Agent 验收**：本轮只用无害夹具。
- **真实 fnOS 安装/升级/回滚**：只在临时目录运行生命周期脚本。
- **全量契约兼容**：60 个分派候选 vs 原版 508 请求 + 71 通知；参数/结果 schema 未齐。
- **安全边界完整**：session token 不是设备认证；命令不是沙箱；文件路径未做 openat2 级并发符号链接隔离。

## 6. 复现命令与结果（本轮实际）

```bash
export PATH=${RUST_TOOLCHAIN_BIN}:$PATH
export CARGO_HOME=${CARGO_HOME}
cd ./

python3 -I scripts/framework-inventory.py
# Antumi rpc.ts: {'requests': 508, 'notifications': 71}
# domains= {'requests': 53, 'notifications': 39}
# Agker statically declared RPC candidates: 60
# Agker registry constants: 6

scripts/verify.sh
# exit=0；fmt/clippy/test/JS/包检查负例/脚本语法全部通过
# 测试合计 149：17 + 37 + 6 + 17 + 60 + 12
```

```bash
AGKER_SKIP_NODE=1 AGKER_NOSIGN=1 fpk/build.sh 0.1.8-13
# 内部样包：PASS deliver/agker-0.1.8-13-x86.fpk: version=0.1.8-13 files=25
# size=5,139,178 bytes
# sha256=e004fbb2b9a8a2521a294b38a952654fafe49a6e557779a6476f63b716d1f59e

scripts/package-check.sh deliver/agker-0.1.9-2-x86.fpk
# 最终候选：PASS: version=0.1.9-2 files=25 size=5,139,671 bytes
# sha256=4996b9fd250d289c01fdb294ec18660295bbe76978e3ed40009f4998d0495719

python3 -I scripts/test-package-lifecycle.py deliver/agker-0.1.9-2-x86.fpk
# PASS：预安装不建数据；启动/状态/幂等/停止；数据与 npm 保留；
# 升级备份；端口保留；忙碌锁拒绝；复用 PID 不误杀；扁平布局复用；
# 双布局冲突拒绝；卸载保留；包内二进制强制重启恢复
```

说明：

- `0.1.9-2` 是主线按新文件名构建的**最终本地候选**；本轮只做只读包校验与临时目录生命周期测试，未签名、未上传、未安装到 NAS。
- `0.1.8-13` 是内部验证样包，保留作证据；`0.1.9-1` 是更早的历史样包，不应作为最终候选。
- 包内未包含数据库、会话、`.env`、私钥或 `devcert`；包检查器对此有负例测试。
- `scripts/package-check.sh` 无参数时校验 `deliver/` 中最新的 `agker-*.fpk`；`--all` 逐个校验全部保留包并汇总失败（历史旧包缺少当前强制文件时会如实失败）。

## 7. 未验证 / 阻塞

1. 真实 fnOS 应用中心的安装、保数据升级、回滚：本轮只在临时目录执行解包后的生命周期脚本，**未碰 NAS**。
2. 真实 Claude/Codex/Gemini 供应商回合、登录态、工具审批：本轮只用 `tests/fixture-claude.mjs`。
3. 框架代理只运行语法检查；主线随后独立执行 `ui-workbench.mjs`（55 条断言，含 Markdown/补播回归）和 `ui-real-gateway.mjs`（包内程序与资源，10 组 + task UI 闭环）均通过。它们使用隔离 CLI 夹具，不替代 NAS 或供应商验收。
4. 完整 Git 写操作、worktree、附件、预览、MCP、技能、渠道、手机配对：未实现/未验收。
5. 508 个请求方法的逐项契约兼容：未完成；60 个候选仅为静态分派名。
6. `Supervisor` 尚未由 `agker-web` 使用；接入后仍需验证与网关生命周期、锁、任务的交互。
