> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 十路整改后独立复核

本文件记录第二轮独立审查，不替代 `docs/17` 已完成的本地验收，也不宣称真实供应商/NAS 升级完成。

> 本批交付时结论：独立复核确认的阻断项均已修复。最终0.1.9-5的204项Rust/strict Clippy、源码及包内完整Chromium门禁、生命周期检查均通过；旧包在新增焦点回归中按预期失败。当时包已上传且升级预检通过，但未安装（NAS为0.1.9-2）。**2026-12-13后续只读查询已确认NAS运行0.1.9-5/4790**，安装时间、执行方及保数据升级未由本批验收。真实供应商推理未验收。后续协作/外观/手机批次见docs/23。

## 调度与职责

- 三项目与社区研究：已回收，结论见 `docs/16`，不重新派人重复检索。
- 五路实现：沿 `docs/14` 的 CSS、HTML、模型管理、会话消息、任务/工作区可访问性文件边界；上一批已合并并通过本地门禁。已完成代理不套用五分钟规则。
- 集成：主线维护统一合同、包检查与文档；确认缺陷交还对应范围实施，不允许多人同时覆盖同一文件。
- 独立后端审查：检查服务商与路由绑定、并发隔离、上下文边界、失败关闭和密钥泄漏；只读，不受现有全绿结论约束。
- 独立浏览器审查：实际 Chromium 检查模型管理异步选择/失效响应、加载与焦点、真实本地网关交互；只读，临时实验在自建目录执行。

只有未完成且连续五分钟没有活动的代理才换手；有实际活动不因为运行总时长超过五分钟而更换。不新开无工作量的代理凑十人。

## 当前集成门禁

- 新执行 `scripts/verify.sh`：exit 0；包含 fmt、strict Clippy、194 项 Rust 测试、24 个 JS 文件/3 个内联块语法、包负例与生命周期 shell 语法。
- 补强包检查器：`lib/model-manager.js` 和 `lib/panel-resize.js` 成为必需资源，不依赖可选 build-info 才发现缺失；新增两个遗漏负例，并补充合法完整合成包的接受正对照，防止检查器“全部拒绝”却假绿；包检查回归总计 12 项通过（11 项拒绝负例 + 1 项接受正例）。
- 既有 `0.1.9-3` FPK 用更新后的检查器验证通过；包本身未覆盖重建，SHA256 仍为 `f09be3061bc46b0f8bd65331460dbacf3f7bba37d9bbcf46727c7637e09b1878`。
- 已修正文档15/16中的过期“第一轮未全绿”状态，保留历史失败与最终通过的区别。
- 新执行 `scripts/test-browser.sh`：完整串行 Chromium 门禁 exit 0，模型路由 E2E 81/81；隔离产物 `/tmp/agker-browser-gates-ptu566`，命令输出为本会话 `tasks/baljzf03u.output`。
- 新执行 `scripts/test-package-lifecycle.py deliver/agker-0.1.9-3-x86.fpk`：包检查、生命周期、备份/保留数据及 fixture 强制重启恢复通过。
- 独立审查尚在进行，结论与后续修复在下节追加；不得提前记为无缺陷或完成。

## 审查结果与整改

1. 浏览器审查确认：服务商表单取消/保存关闭后移除了焦点元素，焦点落到 BODY，缺少返回触发按钮的闭环。模型管理范围实现者已修复，仅改 `dist/lib/model-manager.js` 与其 Chromium 测试。新增来源解析/重渲染后稳定定位/删除后新增按钮回退/表单代次防迟到响应；独立原审查者重新读实现并运行真实 Chromium，49 项断言通过，确认原焦点缺陷已修复。
2. 后端首审代码检查提出：旧 provider 设置迁入 profile 后仍被 no-route 兼容路径读取，可能在 profile 禁用/删除后继续使用旧凭据。首审未运行测试且未读完隔离代理，因此不把整个审查记为完成验收。主线补真实 Chromium + 真实旧库迁移回归：旧 debug 二进制的原80项通过；新用例成功导入/发现/停用到83项，随后确认错误：`legacy disabled no-route: no obsolete provider injected into any launched fixture`（`/tmp/agker-legacy-before.log`）。替换后端实现者已完成单一权威来源/失败关闭接线；前实现者外部服务异常结束，未把异常文本当用户指令。主线重建 debug 后实际网关 + Chromium **99/99**通过（`/tmp/agker-legacy-after.log`）：新导入记录精确 profile ID，启用时仍经独立代理；停用/删除/重启后不注入旧凭据、不请求旧上游；旧 v1 标记无法确定原 profile 时返回 unbound 并失败关闭；页面显式绑定可恢复执行。前端继承默认/拒绝提示和最终整套门禁仍在收尾。
3. 首审另提出 scope 含密钥派生摘要。其风险须结合相同数据库本已保存 provider secret 判断，尚不认定发布阻断；不能为了去摘要而破坏 key 变化时的上下文隔离。
4. 补充只读审查覆盖首审因工具故障未完成的隔离代理/路由转发范围，指出失败上游响应正文透传可能带出敏感诊断，以及 Responses 流式分支在状态检查前执行（JSON 401/429 变502，SSE 错误可能变200）。实现者先跑失败矩阵复现，再修复，仅改 routes 与 proxy tests：非 2xx 保持 HTTP 状态、只返回本地常量协议错误、不读取上游错误正文/转发头；Responses 先验状态再进流式分支。51 项 proxy 测试通过；独立原审查者读取实现并复跑9个定向测试，覆盖60种错误组合、无界错误正文不等待、成功正文不变、增量首事件，确认两项已修复。这里未发生真实密钥泄漏，证据来自合成夹具。
5. 模型管理补充路由来源说明：干净库原生、继承启用的迁移默认、迁移默认停用/丢失/无法关联、环境固定优先；未绑定与清除操作不再一律声称回到原生。真实 Chromium mock 测试从49增至81项通过。
6. 不把模型强制钉住、进行中流断开等尚未证明的边界列为“已修复缺陷”；单独保留架构限制。

## 修复后门禁与历史失败

- `scripts/verify.sh` exit 0：**204 项 Rust tests**（agentd17、agents37、proxy51、store80、web19），fmt、strict Clippy、JS/内联语法、12项包检查正负例、shell语法通过。日志 `/tmp/agker-final-verify-0194.log`；补充测试后再次执行仍 exit 0（`/tmp/agker-final-verify-0194-after-tests.log`）；准备最终修复包前再次运行后端/语法/包检查门禁 exit 0（`/tmp/agker-verify-final0195.log`）。
- 完整源码 Chromium 首轮 exit 1：模型管理81项、实际网关路由99项等通过，但 `ui-accessibility` 第16条工作区 ArrowRight 焦点断言失败（active ID为空）。未略过该门禁，已交独立代理定位交互缺陷或测试时序，最终回归待跑。日志 `/tmp/agker-final-browser-0194.log`。第二次完整源码门禁仍在同一断言失败，其他各项（含扩展路由103项）通过；日志 `/tmp/agker-source-browser-0194-second.log`。包内曾通过不构成忽略此失败的理由。
- `0.1.9-4` 已构建并通过包检查与生命周期/升级保留/备份/强制重启回归；门禁以**包内 release 二进制与版本戳前端**运行，真实网关场景读取了包内资源；但后续发现组件夹具未采纳资源覆盖变量，不能称全部组件已按包内资源验证。该轮浏览器门禁 exit 0（`/tmp/agker-packaged-browser-0194.log`，产物 `/tmp/agker-browser-gates-wwdcdy`；模型管理81、实际路由99、可访问性40）。源码首轮焦点时序失败仍由专人排查，不以本次包内全绿掩盖偶发问题。尚未交付/上传。
- 迁移独立补审未发现经验证阻断：检查事务/幂等、v1不猜原ID、不复活删除配置、默认优先级、错误不回退、DTO脱敏及共享代理环境专属；首次测试因 PATH 缺 cargo 未执行；补发工具链后独立复跑6个定向迁移/旧配置解析测试全部通过。浏览器未由该审查者复跑，DB失败传播仍属静态检查。

以上确认阻断项修复后，重新执行后端和真实 Chromium 门禁；若影响安装包内容，使用新版本号构建并对包内资源复验，不覆盖已交付候选。

### 发布/安装闸门

1. 间歇焦点问题须给出可复现原因和针对回归，不能仅重试到通过；定位代理外部服务异常退出不算已完成审查，已更换接手者。
2. 只有最终生产资源构建出的包通过全套门禁才上传；记录字节数、SHA256和资源戳；已有远端同名文件先检查，不无条件覆盖。
3. 使用 fnos-cli 应用中心 API 的 `install-fpk --remote-path … --volume-id 1 --dry-run --yes` 预检，不使用 NAS 本机 `appcenter-cli install-local`、不卸载旧版。
4. 预检若仍要求未签名确认，只能走已登录应用中心正常界面确认；无会话则明确阻塞，不能改全局信任或绕过检查。
5. 升级后必须重新读取版本/状态并做真实浏览器检查，再分别记录数据保留和真实供应商是否验证；上传/预检不能冒充安装。

## 包内路由来源的补充验收

在99项执行路由断言之外，新增4项读取真实页面（非 mock）：继承启用的旧默认不声称原生、停用默认明确拒绝、删除后重启仍显示默认缺失、旧v1无法关联时提示重新绑定而非原生回退。包内二进制+包内前端复跑 **103/103** 通过，日志 `/tmp/agker-provenance-e2e-0194-retry.log`。第一次补充运行因新增断言引用不存在的测试辅助函数 `route` 失败；补齐仅测试用的 locator 后全绿，未改生产代码或跳过断言。

## 框架复核快照（本轮实际运行）

重新执行 `python3 -I scripts/framework-inventory.py`，输出 `/tmp/agker-framework-inventory-0194.txt`：Rust workspace仍是6个crate，无新增Node后端。agker-agentd为1,011行，agents为3,356行，protocol为89行，proxy为2,560行，store为4,910行，web为3,753行；其中包含内联测试，**不是生产功能覆盖率**。原版请求508/通知71及协议文件摘要未变。存储静态表声明现为21张，新增服务商、Agent模型路由、迁移标记等。

旧扫描器只识别部分分派语法，当前输出43个静态RPC候选但漏掉provider/agentModels等实际通过端到端测试的方法，因此不拿它计算覆盖率，也不据此声称接口减少或完成全量协议迁移。统一契约/独立daemon/PTY/完整有序schema迁移等缺口仍按docs13保留；本轮新增的模型迁移标记不等于全库迁移框架。agker-web组合根仍偏大（main.rs 1,778行），多服务商整改没有顺带解决架构分层。

## 最终0.1.9-5验收与交付

- 生产修复：`dist/task-view.js` 的原生 `close` 事件是排队派发，原处理器无条件恢复 opener，会抢走用户已移到工作区的焦点。现在重新打开时忽略旧关闭事件；焦点已主动移到对话框外时保留新焦点。正常 Escape 恢复任务卡片的行为保留。
- 确定性回归：同一个JS任务内 `dialog.close(); tab.focus()`，等待真实close事件后检查焦点。主线以旧0.1.9-4解包资源执行新用例，按预期exit1：`queued task close does not steal focus already moved to workspace`（`/tmp/agker-focus-old-package-negative.log`）。最终源码和新包通过，不以多次重试替代根因修复。最终可访问性套件实际输出42项，以主线最终输出为准，不采用代理报告的43项计数。
- 纠正测试覆盖漏洞：workbench mock server、model-manager、panel-resize、accessibility四组夹具统一读取 `AGKER_TEST_PUBLIC`；门禁打印实际binary/public目录。之前部分组件读取源码，不再声称旧包已全组件验收。
- 最终后端与语法：`scripts/verify.sh` exit0，204项Rust及strict Clippy；焦点和测试资源修复后再次执行仍exit0（`/tmp/agker-verify-final0195-post-focus.log`）。
- 源码完整Chromium门禁exit0（`/tmp/agker-source-browser-final0195.log`，截图 `/tmp/agker-browser-gates-7dh3un`）。
- 包内完整Chromium门禁exit0（`/tmp/agker-packaged-browser-final0195.log`，截图 `/tmp/agker-browser-gates-vwkw9d`）：侧栏15、工作台61、模型管理81、可访问性42、实际网关设置与重启、模型路由103、强制重启恢复全部通过。执行Agent及上游仍是隔离无副作用夹具，不冒充真实推理。
- 生命周期/备份/数据保留/强制重启：最终包exit0（`/tmp/agker-lifecycle-final0195.log`）。这验证隔离安装目录，不等于云NAS数据保留已验收。
- 交付包：`deliver/agker-0.1.9-5-x86.fpk`，5,251,964字节，SHA256 `269862d1f2f1d57f890402255292d465b0e94e917605d7586eb76e9725081a1a`。
- 包内资源戳：`0.1.9-5-788b8ea86e09a5fe`；二进制SHA256 `3cda5b18acf3bcdc1c691ffcca9240ebb0402077541bc7487b0f95e217ee8e76`。
- 上传：第一次连接中断，只留下0字节 `.fpk.~#0` 占位，未误报成功也未删除远端文件；无覆盖重试成功，远端 `<NAS_PRIVATE_UPLOAD_DIR>/agker-0.1.9-5-x86.fpk` 列表字节数5,251,964。未远端重算SHA256。
- 预检：显式保留 `launcher_port=4790` 后dry-run exit0；`canUpgrade=true`、系统版本匹配、unsigned / `requiresConfirmation=true`、`install_task_id=null`。没有启动安装，也没有卸载或绕过签名。
- 浏览器实际打开目标应用中心入口后落到 `/login`，没有已登录确认会话；已关闭浏览器。预检后只读查询仍为running / 0.1.9-2 / 4790。升级需用户在应用中心登录并正常确认该未签名包。

## 仍未完成

- 实际供应商推理、真实 Codex CLI 运行时证明。
- NAS 保数据升级和真实业务验收：后续已只读确认0.1.9-5运行，但本批仅证明上传/预检，不能据此补记当时安装成功或数据保留已验收。新版候选状态以docs/23为准，不用旧0.1.9-3/4替代。
- `docs/07/12/16` 列明的其余全量对齐缺口，不纳入本批门禁通过声明。
