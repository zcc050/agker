> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 里程碑状态（历史记录）

> 本文是历史记录：其中“完成”只代表当时列出的局部测试，**不代表 Antumi 全量对齐或产品验收通过**。当前验收基线见 `07-full-parity-baseline.md`。

| 工作包 | 状态 | 证据 |
| --- | --- | --- |
| M0 骨架 | 完成 | `cargo build`；`/health` `{"ok":true,...}`；静态页返回 |
| M1-a agentd（进程/输出） | 完成 | `cargo test -p agker-agentd` 2 passed（行回调、缺失程序） |
| M1-0 存储层 | 完成 | `cargo test -p agker-store` 1 passed（会话/消息往返） |
| M1-0 RPC 会话四方法 | 完成 | WS 冒烟：conversations.create → messages.append → messages.list → conversations.list |
| M1-0 agents.list | 完成 | 假 CLI 冒烟：`{"id":"claude","installed":true,"version":"2.1.337 (Claude Code)"}` |
| M1-b Claude Code 回合 | 完成 | `cargo test -p agker-agents` 5 passed（事件顺序、provider/env 注入、坏 JSON 容错、缺失程序、tool_use/delta） |
| M1 服务端 chat.send | 完成 | WS 冒烟：`chat.event` 依次 started→text→text→result→exited；数据库存下 user/assistant 两条 |
| M1-c 最小前端 | 完成 | 浏览器实测：新建会话 → 发送「你好」→ 流式渲染 `你好，我是假 Agent。`，健康状态「已连接」 |
| M2 任务（第一刀） | 完成 | 表 + `tasks.create/list/setStatus`，WS 冒烟 `created pending → set ok → list [[写文档,running]]` |
| M2 看板 + 运行 | 完成 | 浏览器实测：新建任务 → 点「运行」→ 自动进「待验收」→ 点「完成」移出；代理/回合复用 `tasks.run` |
| M2 团队/群聊存储 | 完成 | `cargo test -p agker-store` 5 passed（squad 往返、parent 关系、agent 列、旧库重开幂等）；`squads`/`squad_members` 新表，`messages.agent`、`tasks.parent_id` 由 `PRAGMA table_info` 判定后 `ALTER TABLE` |
| M2 团队/委派 RPC | 完成 | 假 CLI 冒烟：`squads.create/list/send` 与 `tasks.delegate/children`；成员 `codex` 未安装时返回 `code=-32002`，`claude` 仍正常回复；子任务 `review`、父任务保持 `pending` |
| M2 前端三标签 + 团队页 | 完成 | 浏览器实测：会话/任务/团队切换；团队页按 Agent 分行流式追加，未安装 Agent 灰显；任务卡显示「子任务 N」与「委派」按钮，子任务标题带 `↳` |
| M2 自验收 | 完成 | `cargo test --workspace` 22 passed / 0 failed；`cargo build` 成功 |
| M3 三协议代理 | 完成（OpenAI-Chat 上游） | `cargo test -p agker-proxy` 10 passed；手工验证 `/v1/messages` 非流式回译、SSE 事件顺序完整；Anthropic 上游与 Responses 流式仍 501 |
| M3 全链路 | 完成 | 假 Claude → Agker 本地代理(3427) → mock 上游 → 事件 `started,text,result,exited`，最终文本 `hi from upstream` |
| M4 Agent 目录与安装 | 完成 | `agker-agents` 新增 `CATALOG`（10 个 Agent 的 npm 包/可执行名）、`install_agent`、`uninstall_agent`；`cargo test -p agker-agents` 10 passed（假 npm 参数断言、安装后 locate、npm 缺失文案、卸载、未知 Agent） |
| M4 安装 RPC | 完成 | 假 npm 冒烟：`agents.install` 立即返回 `{started:true}`，事件 `install×3 → done`（version `0.9.1-fake`）；重复调用返回 `{started:false,busy:true}`；`agents.uninstall` 返回 `{ok:true,version}`；`agents.list` 增加 `available`/`installable` |
| M4 前端智能体页 | 完成 | 浏览器实测：第四个标签「智能体」渲染 10 行，未安装显示「安装」、已安装显示版本与「卸载」；点安装后变为 `已安装 · 9.9.9-fake`；npm 不可用时顶部提示且按钮禁用 |
| M4 自验收 | 完成 | `cargo test --workspace` 27 passed / 0 failed；`cargo build` 成功；WS 冒烟 `SMOKE_PASS` |
| M4 运行时引导 Node（方案一） | 完成 | `agker-agents/runtime.rs`：npmmirror 下载 + SHASUMS256 校验 + `tar -xzf` + libatomic 兜底；`cargo test --workspace` 36 passed；真实镜像下载后 `node v22.22.0` / `npm 10.9.4`；WS 冒烟 `node → install → done` |

## M4 运行时引导 Node（方案一，本轮）

- 目标：fpk 保持 4.5MB，不携带 Node；首次安装 Agent 时把 Node 下载到 `$AGKER_HOME/node`。
- 解析顺序：`AGKER_NODE`/`AGKER_NPM` 指向现存文件 → 直接用，**不下载**（指向不存在的文件时忽略，因为启动脚本会无条件导出这两个变量）；否则 `$AGKER_HOME/node/bin/{node,npm}` 已存在 → 复用；否则下载。
- 下载：`https://registry.npmmirror.com/-/binary/node/v22.22.0/node-v22.22.0-linux-x64.tar.gz`（先 HEAD，跟随 302；404 回退 `v22.21.0`），落到 `$AGKER_HOME/node-download.tar.gz`。
- 校验：同版本目录的 `SHASUMS256.txt`，按文件名后缀匹配取第一列 SHA256；取不到校验文件或没有该文件名 → **失败**，不静默跳过。
- 解压：`tar -xzf` 到 `$AGKER_HOME/node.tmp`，把 `node-v22.22.0-linux-x64/` 重命名为 `$AGKER_HOME/node`；成功后删除压缩包与临时目录。
- 失败清理：`node`、`node.tmp`、`node-download.tar.gz` 一并清除，避免下一次信任半成品。
- libatomic：`node/lib/libatomic.so.1` 缺失时依次尝试 `AGKER_LIBATOMIC`（仅当指向现存文件）→ `ldconfig -p`（优先 x86-64）→ 报错提示安装 `libatomic1`；启动子进程时 `LD_LIBRARY_PATH` 前置 `node/lib`。
- 下载开关：`AGKER_NODE_DOWNLOAD=0` 禁止下载；此时 `ensure_node` 直接失败并给出设置 `AGKER_NODE`/`AGKER_NPM` 的提示。
- `agents.list {}` 每项新增 `nodeReady`；`installable = nodeReady || 允许下载`（Node 缺失不再禁用按钮）。
- `agents.install` 事件顺序：`{phase:"node",line:"preparing runtime"}` → `{phase:"node",line:"node:checking|downloading|verifying|extracting|libatomic|ready"}` → `{phase:"install",line}` 逐行 → `{phase:"done",version}`；任一阶段失败发 `{phase:"failed",error}`。
- 前端：`nodeReady=false` 时显示「首次安装会下载 Node（约 50MB）」并保持「安装」可用；`phase:"node"` 事件显示「准备运行环境…」。
- 回合启动：子进程 `PATH` 前置 `$AGKER_HOME/node/bin`、`LD_LIBRARY_PATH` 前置 `$AGKER_HOME/node/lib`（`TurnSpec.env`）。
- 证据：`cargo test --workspace` 36 passed / 0 failed；`cargo build` 无告警；本地 axum mock 覆盖下载/校验/解压与校验失败；真实镜像 `node v22.22.0`、`npm 10.9.4`；WS 冒烟 `agents.list nodeReady=true` → `agents.install` 事件 `node → install → done`；`AGKER_NODE_DOWNLOAD=0` 时事件 `phase:"failed"`。

## M4 Agent Manager 契约（本轮）

- 目录：`claude=@anthropic-ai/claude-code`、`codex=@openai/codex`、`opencode=@opencode/cli`、`gemini=@google/gemini-cli`、`kimi=@moonshot-ai/kimi-code`、`codebuddy=@tencent-ai/codebuddy-code`、`dsh=@deepseek-ai/dsh`、`pi=@earendil-works/pi-coding-agent`、`mcode=@minimax-ai/code`、`zcode=zcode-app-cli`。
- 安装前缀：`AGKER_NPM_GLOBAL`，未设置时用 `$AGKER_HOME/npm-global`；可执行文件在该前缀的 `bin/` 下。
- npm 解析：`AGKER_NPM` 优先；未设置时从 `PATH` 找 `npm`。找不到返回 `npm not found: install Node.js or set AGKER_NPM`。
- `agents.list {}` → `[{id,available,installed,installable,nodeReady,path,version}]`；`available` 表示在目录中，`installable` 表示 Node 可用或可引导（方案一后不再要求系统 npm）。
- `agents.install {id}` → `{started:true}` 或 `{started:false,busy:true}`；后台执行 `npm install --global --prefix <prefix> --registry https://registry.npmmirror.com --no-audit --no-fund <pkg>`，超时 600s。
- 安装过程通知：`{"method":"agent.event","params":{id,phase:"install",line}}`、`{id,phase:"done",version}`、`{id,phase:"failed",error,line?}`。
- `agents.uninstall {id}` → `{ok:true,version?}` 或 `{ok:false,error}`；同步等待 npm 完成。
- 并发保护：同一 id 安装中再次 `agents.install` 返回 `busy`，`agents.uninstall` 返回 `{ok:false,busy:true}`。

## M2 团队与委派契约（本轮）

- `squads.create {name, agents:[agentId]}` → `{id,name,created_at,members}`
- `squads.list {}` → `[{id,name,created_at,members}]`
- `squads.send {squadId, prompt}` → `{replies:[{agent,ok,code,text}]}`；按成员顺序执行，`chat.event` 额外携带 `squadId` 与 `agent`
- `tasks.delegate {id, agent, prompt}` → `{task,taskId,conversationId,status,code,failed,message}`；子任务 `parent_id=id`，父任务状态不变
- `tasks.children {id}` → 子任务数组
- 迁移：新增 `squads`/`squad_members`；`messages.agent`、`tasks.parent_id` 先 `PRAGMA table_info` 判断再 `ALTER TABLE`，重复启动不报错

## 自验收口径（M1/M3/M5 由我执行）

- M1：`cargo test` 全绿；假 CLI 跑通回合事件；真实机器上 `claude --version` 能探测。
- M3：mock 上游验证三协议翻译（Anthropic/Responses/Chat）；magpie 不可达时回落自定义 provider。
- M5：飞牛全新安装、升级、`~/.antumi → ~/.agker` 迁移三项全过。

## M5 早期端到端（2026-12-11 18:30）

- 打包：`fpk/build.sh 0.1.0-3` → `deliver/agker-0.1.0-3-x86.fpk`（4.4MB）。
- 隔离测试 NAS安装（EasyTier 直传，30s）：`appcenter-cli install-fpk ... -e launcher_port=4790`。
- 服务：`http://127.0.0.1:4790/health` → `{"ok":true,"core":{"port":4790,"protocol_version":1}}`。
- 浏览器实测：三标签（会话/任务/团队）渲染正常；新建任务「隔离测试 NAS上验证 Agker」出现在「待办 · 1」。
- 踩坑记录：`install-fpk` 对已存在应用不升级；一次半装留下的 `appcenter.app` 行（`agker|0.1.0-2|start`）会让后续安装静默空转。清理方式：删 appcenter 库中该 app 的记录 + 残留目录后重装（仅测试机可这么做）。

## M4 Agent Manager（代码完成，真机安装受打包阻塞）

- 代码：`agker-agents/install.rs` + `agents.install/uninstall` + 智能体页；`cargo test --workspace` 27 passed；假 npm 冒烟 install→done、busy 保护、卸载。
- 真机阻塞：Agker 包内没有 Node/npm。尝试把 antumi 包里的 Node 一起打进 fpk（二进制、解引用、打成 node.tar.gz 三种）都会在 fnOS 的 "Verifying files" 阶段失败 `code 10111`；而 4.5MB 的小包（无 Node）可以正常安装。对照：antumi 自己的 69MB 包能装，差异原因未查明（appcenter 只回 10111，无细节日志）。
- 当前隔离测试 NAS：`agker-0.1.0-7`（无 Node）运行中，`/health` 正常；智能体页可用，但点安装会提示未检测到 npm。
- 下一步方案（择一）：
  1. 运行时引导 Node：首次安装 Agent 时从 npmmirror 下载 node 压缩包到数据目录并解压，校验 SHA256；包体保持 4.5MB。
  2. 继续查 10111：对比 antumi 包与 agker 包在 appcenter 校验中的差异（可能需要 appcenter 调试日志或 fnpack 校验逻辑）。

## M4/M5 真机修复（2026-12-11 21:5x，0.1.5-1）

这一轮把「隔离测试 NAS上装完 Agent 却用不了」的整条链路打通，并补上模型接入的界面配置。

### 修掉的三个真 bug

1. **安装回调挂死 → 应用中心判安装失败（`install/status` 10900 / 空 outputText）**
   - `cmd/install_callback` 的 `set_entry` 会执行 `<server>/bin/agker --print-entry`。旧二进制**不解析参数**，直接 `main()` 起服务常驻，回调永不返回；应用中心把安装判成失败，还留下一个占着 4790 的幽灵进程。
   - 修法：`agker-web` 的 `main()` 增加 `--print-entry` 分支，改写 `<appdest>/ui/config` 里的入口端口后**立刻退出**（`print_entry()`）。已用临时目录验证改写正确、进程立即结束。
2. **npm 是 `#!/usr/bin/env node` 脚本、私有 Node 不在 PATH → `spawn()` 秒失败**
   - `install.rs` 里 `run_npm` / 卸载 / `probe_version` 三处都是裸 `Command::new`，子进程没有 PATH/LD_LIBRARY_PATH；NAS 上 npm 是 symlink→`npm-cli.js`，`env node` 找不到解释器，npm 一个字都没输出就失败，于是「下好了 Node 却没有 npm-global」。
   - 修法：新增 `Exec`/`command_for`/`runtime_for`，三处 exec 统一经 `apply_runtime_env` 注入 `bin` 与 `lib`；安装/卸载/探测全量写 `$AGKER_HOME/logs/agent-install.log`；`uninstall` 不再吞掉输出。
   - 回归：新增 npm shim（`#!/usr/bin/env node`）+ 假 node 的测试，`cargo test -p agker-agents` 25 passed。
3. **新增 `agents.log` RPC**：NAS 上没有可达 shell 时，安装日志只能从应用自身取，`agents.log {lines}` 直接回读 `agent-install.log`。

### 新增：第三方模型接入（应用内可配）

- store 增加 `settings` 表（`get_setting` / `set_setting` / `provider_settings`）。
- 网关启动时 provider 解析顺序：环境变量 `AGKER_UPSTREAM_BASE_URL` → 应用内保存的 `provider.*` 设置。
- `agker-proxy` 的 `ProxyState.upstream` 改为可热替换（`RwLock` + `upstream()`/`set_upstream()`），改上游不重启、不重新绑定端口。
- 新增 RPC：`provider.get`（回 baseUrl / hasKey / keyHint 掩码 / enabled / proxy 地址）、`provider.set`（保存并即时启停本地代理）。
- 前端新增「模型」标签页：上游地址 + API Key + 启用开关，保存即生效；密钥只落本机，回显仅 `****后四位`。
- 端到端实测（隔离测试 NAS，mock OpenAI 上游）：
  - `provider.set` → `{"ok":true,"proxy":"http://127.0.0.1:3426"}`
  - `chat.send` → `started` → `text: 你好，我是 mock 上游，一切正常。` → `result` → `exited code 0`
  - 即 Claude Code（Anthropic 协议）经本地代理翻译到 OpenAI Chat 上游，流式回传。

### 多 Agent 接入（顺带补齐）

- 新增 `agker-agents/src/launch.rs`：按 agent 给出非交互命令行与输出格式（`claude` stream-json / `codex exec --json` 走 stdin / `gemini -p` 纯文本 / `dsh --profile headless` / `mcode exec` / `zcode --prompt`）。
- `agentd::SpawnSpec` 增加 `stdin`；`turn.rs` 按 profile 选参数与解析方式，`Plain` 模式逐行转 text。
- 仅 ACP 的 4 个 Agent（kimi / codebuddy / opencode / pi）安装后可识别，但对话时明确回 `-32005` 并提示当前支持范围，不再静默失败。`agents.list` 增 `chatCapable`，前端灰显「仅 ACP」。

### 部署证据（隔离测试 NAS = nas.example.invalid）

- 打包：`AGKER_SKIP_NODE=1 AGKER_NOSIGN=1 fpk/build.sh 0.1.5-1` → `deliver/agker-0.1.5-1-x86.fpk`（4.6MB）。
- 安装：`appcenter-cli uninstall agker` → `install-fpk ... -e launcher_port=4790`（**必须用 NAS 本机的 appcenter-cli**；fnos-cli 走 app-center HTTP API 时对未签名包一律 `install/status 10900`，除非在 UI 里勾「继续安装」）。
- `/health` → `{"ok":true,...}`；`agents.list` → claude `installed:true, version:"2.1.341 (Claude Code)"`。
- 日志实测：`npm: .../node/bin/npm install --global ... @anthropic-ai/claude-code` → `exit Some(0)` → `claude ready (2.1.341)`。
- 已撤销的早期做法：不要先卸载应用；保数据升级必须走应用中心正常手动安装，并先备份。`install-local` 不可用于升级。
