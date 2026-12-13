> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 工作区后端：第一批可运行接口（未完成全量对齐）

## 范围与原版依据

对照 `antumi-fork/packages/protocol/src/rpc.ts` 的 `files.*`、`git.*`、`terminals.*`、`projects.*`、`ports.list`，以及 `core/src/workspace.ts`、`port-service.ts` 和 `daemon/src/listening-processes.ts`。

这一批实现的是**新 Agker 契约**，不宣称兼容原版完整 RPC：真实项目注册、文本文件列读写、只读 Git、Linux 监听端口、显式 argv 后台命令。没有用空表或假数据代替终端、计划、渠道等完整能力。

## 信任边界（集成前必读）

- 每个本页 RPC 必须有 `params.token`，值取当前 `/session`。
- `/session` 和 `/rpc` 拒绝与 Host 不同的浏览器 Origin；`/session` 响应 `Cache-Control: no-store`。
- **这不是设备鉴权。** 当前已有 `/session` 仍向可连接服务器的非浏览器客户发 token。不能因此把服务裸露到不可信网络。
- 工作区根为 `$AGKER_HOME/workspaces`。额外根须管理员通过 `AGKER_WORKSPACE_ROOTS` 显式配置（Unix 冒号分隔）；注册项目不能扩大该范围。
- 文件路径相对项目根；拒绝 `..`、绝对路径、逃逸符号链接、`.git` 内部；只允许普通 UTF-8 文件，最多 2 MiB、单目录最多 5000 项。
- 当前 canonicalize + 最终组件 O_NOFOLLOW **不是针对同时修改父目录符号链接的强隔离机制**。项目内不能放不可信协作者；文件访问还需要后续 descriptor-relative/openat2 强化才能声称抗并发 symlink race。
- `files.write` 必须携带上次读取的 SHA-256 revision；保存前检查两次，不匹配拒绝。不宣称能与外部编辑器实现原子 CAS。
- 写入/注册/遗忘/启动/取消必须 `confirm:true`。文件删除、Git 提交/推送/重置没有实现，避免误伤现有工作。
- 命令默认关闭，只有服务端 `AGKER_ALLOW_COMMANDS=1` 才允许启动；请求还需 `confirm:true`。执行 argv 数组，不拼 shell，但用户显式选择 sh 等解释器等同于允许其执行代码。
- 命令以应用 OS 用户运行，**不是沙箱**；cwd 路径校验不限制程序读写 cwd 外文件。环境只继承 PATH/HOME/LANG/LC_ALL/TERM/TMPDIR，不继承应用 provider/token 环境；但同 OS 用户仍可能读取其数据文件。
- 后台命令不是 PTY：stdin 关闭，无交互、无 resize。超时 1–600 秒（默认 60），stdout/stderr 各 256 KiB，最多 64 个内存任务，满时回收最早已结束任务；Unix 对取消/超时/结束清理进程组。命令历史不持久化，服务重启后丢失。

## 方法

以下每项都需要 `token`。

| 方法 | 其他 params | 返回 |
|---|---|---|
| `workspace.capabilities` | 无 | roots、commandsEnabled、fileLimit、pty=false、gitWrite=false、sandbox=false |
| `projects.list` | 无 | `[{id,name,path,createdAt}]`，SQLite 持久化 |
| `projects.add` | path（授权根内现有绝对目录）、name?、confirm | Project；同 canonical path 幂等 |
| `projects.forget` | id、confirm | `{ok}`，只删注册记录、不删文件；**被任一会话选中时拒绝**并返回 `project is referenced by one or more conversations` |
| `files.list` | projectId、path（默认 `.`） | `[{name,path,kind,size}]`；symlink 仅标记 |
| `files.read` | projectId、path | `{path,text,revision}` |
| `files.write` | projectId、path、text、revision、confirm | `{path,text,revision}`；已有文本文件原子替换、保留权限 |
| `files.create` | projectId、path、text、confirm | 同上；create-new，不覆盖已有文件 |
| `files.mkdir` | projectId、path、confirm | `{ok}`；不递归、不覆盖 |
| `git.status` | projectId | `{text,exitCode}`，porcelain v2 + branch |
| `git.diff` | projectId | `{text,exitCode}`，未暂存 diff、禁 ext-diff/textconv |
| `git.log` | projectId | `{text,exitCode}`，最近 50 条 sha/author/time/subject |
| `ports.list` | 无 | `{ports,scope,canStop:false}`；真实 `/proc/net/tcp{,6}`，namespace 范围、PID 归属未知，不冒充会话独占端口 |
| `commands.start` | projectId、path?、program、args 字符串数组、timeoutSecs?、confirm | CommandSnapshot |
| `commands.list` | 无 | CommandSnapshot[] |
| `commands.get` | id | CommandSnapshot |
| `commands.cancel` | id、confirm | `{ok}`，取消之后轮询 get 获取最终状态 |

错误目前走 JSON-RPC `-32010` 与可读 message；没有静默返回空数据。Git 无仓库、缺 git 或执行失败都会返回错误。

## 会话项目绑定（store 层，尚未暴露 RPC）

这一批只做持久化 typed API，**未接 RPC / 未接 run_turn cwd / 未做上下文拼接或 CLI resume**。

- `ConversationConfiguration { conversationId, projectId? }` 位于 `agker-protocol/src/workspace.rs`；`projectId=null` 明确表示未绑定，不是缺字段。
- 存储表 `conversation_configuration(conversation_id PRIMARY KEY REFERENCES conversations ON DELETE CASCADE, project_id REFERENCES projects)`，`conversation_id` 唯一、`project_id` 可空并有查询索引；随原有 `Store::open` 幂等迁移创建。
- `Store::get_conversation_configuration(id)`：会话不存在返回 `None`；存在但未写入返回 `{id, projectId:null}`。
- `Store::set_conversation_project(id, Some(project))`：会话或项目任一不存在则返回 `ConversationNotFound` / `ProjectNotFound`，事务内不写入。传 `None` 清空绑定。
- `Store::forget_project(id)` 改为 `forget_unreferenced_project`：项目仍被任一会话选中时返回 `ProjectInUse`，不删注册记录、不碰文件；无引用或不存在才删除（不存在返回 `false`）。
- 项目引用是数据库外键与显式检查双重约束；绑定不会改动项目路径、不复制项目、不创建 worktree。

测试覆盖：旧库（只有 conversations 表）打开后自动加表且旧行保留、绑定跨重开保持、显式解绑、坏会话/坏项目不产生半写入、被引用项目拒绝遗忘。

**已知限制**：删除会话依赖 SQLite `ON DELETE CASCADE`，而本项目连接启用 `foreign_keys=ON`；`set_conversation_project` 没有在 SQL 层捕获外键竞争（并发删除会话的瞬间仍可能由事务串行化处理，SQLite 会报约束错误而非写入坏引用）。主线程接入时，run_turn 的 cwd 仍须调用 `workspace` 的根校验 helper，不能直接信任 `projectId`。

## 验证

```bash
PATH=${RUST_TOOLCHAIN_BIN}:$PATH \
  cargo test --manifest-path .//Cargo.toml \
  -p agker-agentd -p agker-store -p agker-web
```

覆盖：项目幂等注册、遍历/逃逸 symlink 拒绝、二进制拒绝、stale revision 拒绝、create 不覆盖、真实目录、真实 Git 仓库/非仓库、Linux listener 解析、命令 argv/输出/非零退出、取消、超时、输出上限、跨站 Origin、RPC token 拒绝。它们是本地自动化测试，**不是 NAS 验收或 Antumi 全量对齐证明**。

## 尚未实现，不准标完成

1. 真 PTY 生命周期、输入/resize、滚屏恢复、重连与 daemon 独立进程。
2. 原版 Git 分支浏览、历史详情、stage/commit/push、worktree、任务依赖工作树。
3. 会话项目绑定、分支/rewind/审批完整状态机、任务并行取消恢复。
4. 持久化计划/例程调度器（含 cron、时区、重启补偿、并发保护）。
5. Slack/飞书/钉钉真实连接与凭据保护、知识库索引和检索、插件包验证/隔离及自绘页。
6. MCP/技能、设备配对、附件/预览及 Agent 权限系统与这些工作区能力的连接。

这些依赖独立的运行时、协议、迁移和真实场景测试，不能加一个 CRUD 表就叫可用。该批代码未部署、不改现有 NAS 数据。

### 本批实际执行结果

- `cargo test --workspace`：61 passed，0 failed（包含其他并行分工当时已有的 Agent/模型测试，不据此宣称第三方真实模型或 NAS 已验收）。
- `node .tmp/workspace-smoke.mjs`：PASS。启动隔离回环地址 127.0.0.1:19491 与临时 AGKER_HOME，通过真实 HTTP/WS 验证 token、Origin、no-store、项目注册/遗忘、文件创建/读写/revision 冲突、路径逃逸拒绝、命令默认关闭、真实监听端口列表。测试结束关闭进程并删除仅该脚本创建的临时目录。
- `cargo build -p agker-web`：通过。

### 会话项目绑定本批执行结果

- `cargo test -p agker-store`：10 passed（含旧库加表、跨重开保持、解绑、坏引用、被引用项目拒绝遗忘）。
- `cargo test --workspace`：65 passed，0 failed。
- `node .tmp/workspace-smoke.mjs`：PASS（沿用隔离回环与临时数据目录，验证真实 HTTP/WS 路径；断言匹配主线程更新后的错误文案，未改 `workspace.rs`）。
- 未新增 RPC、未改 `main.rs`、未接 run_turn cwd、未部署。
