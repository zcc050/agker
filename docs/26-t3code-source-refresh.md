> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 26 · T3 Code 刷新源码对照（2026-12-13）

> 主线汇编研究者2号的固定源码证据。未启动T3、执行其依赖脚本或发送模型请求；不是像素、手机或供应商验收。旧研究中“OpenCode2不支持”“统一ACP”等结论不能继续用于本commit。

## 来源与许可

- https://github.com/zcc050/t3code.git，main `1b9162fb3b74d9b80a16d4107f7a3ea908f00e94`。
- Commit时间2026-12-12T17:09:12-08:00；独立目录 `agker/.tmp/research-round2/t3code`，`git clone --filter=blob:none`，研究结束工作树无修改。
- MIT，Copyright © 2026 T3 Tools Inc.；LICENSE:1-21。README:108-123另明确品牌标识不随源码许可授权。

以下路径相对上述固定源码根。

## 身份与任务组织

`docs/internals/00_glossary.md:10-16,35-41` 区分Environment、Project、Thread、Session与Worktree：持久Thread可不带worktree，provider进程退出不删除Thread。

- Project目录/多trackedFolders：`packages/contracts/src/orchestrationProject.ts:8-29`。
- Thread持有project、providerInstance、modelSelection、worktreePath、native thread与lineage、归档/置顶/延后/分组：`packages/contracts/src/orchestrationV2.ts:581-675`。
- workspace创建策略root/existing_worktree/worktree：同文件880-905。
- Run/Turn执行周期、attempt/checkpoint/preparation：同文件917-955。
- ScheduledTask触发器有new_thread/continue/fresh_session，不等同Agker业务看板：`packages/contracts/src/scheduledTask.ts:240-281`。
- 子任务/工作流经lineage表达：`orchestrationV2.ts:146-179,243-260`。

Agker保持Task、discussion/execution Conversation、Run、provider native session、checkout独立。本轮只补权威关联与导航，不为每Task强建worktree。

## 导航与空间

`packages/client-runtime/src/state/threadList.ts:28-31,97-144,181-223`：共享状态划分pinned/active/working/snoozed/settled；按身份过滤scope/子会话，group按ID跨Environment而非同名合并。settled分批显示。

`apps/web/src/components/Sidebar.tsx:1187-1213,1429-1490,1533-1544,1605-1610,3322-3342`、`ThreadRouteView.tsx:76-124,194-239`：独立未发草稿路由，首发提升Thread保持视图身份，正文搜索结果汇入，归档与导航失败分开报。

桌面结构：`AppSidebarLayout.tsx:422-515`，`threadSidebarWidth.ts:1-37`，`chat/ChatRightPanel.tsx:14-49`、`chat/RightPanelSurfaceContent.tsx:113-149,212-346`。右侧diff/terminal/preview/files等跟随Thread；不是全局工具页。`apps/web/src/index.css:107-147,221-235,263-298`有sidebar/message/composer/diff语义token。

Agker现已有搜索、归档、按cid草稿和可调侧栏，不能记为全缺。本轮task分组/详情与分区整改已落；独立未发草稿、持久分区、会话Inspector与规模化聚合仍有差距。

## Provider Adapter：双向且按协议分流

公共边界：`packages/provider-core/src/server/ProviderAdapter.ts:101-253,570-611,806-885,923-999`，含instance/session/thread/turn、start/steer/interrupt、审批问答、fork/rollback能力与错误。注册：`apps/server/src/provider/builtInDrivers.ts:31-42`。

### OpenCode不能混称

- `packages/provider-opencode/src/server/driver.ts:125-146,153-205,373-411` 探测版本分流v1/v2原生adapter；native goals另需v2>=2.2.5。
- v1 `OpenCodeRuntime.ts:598-675` 启动serve，内存密码、directory、Basic auth、SDK session与订阅事件。
- v1 `adapter.ts:3576-3587,4437-4459,4488-4522,5105-5128` 精确恢复/问答/权限回传。
- v2 `v2/OpenCode2Client.ts:97-133,146-198` `/api/event` SSE、45秒静默、终结身份兜底。
- `apps/server/src/provider/model-manifest.json:45-66` 当前T3>=0.0.46：OpenCode>=2.0.18 supported；2.0.0—17 unsupported；1.14.19—1.x graceful；更早broken。

这是**T3 built-in native路线**；Orca/Antumi的ACP和Registry另选ACP不能混为一个实现。Agker本轮选受限ACP，未声称移植T3双代native server。

### Kimi与ACP特例

`packages/provider-acp-registry/src/server/adapter.ts:218-303`识别kimi-code/本地kimi。`kimiAcp.ts:15-134`对end_turn假成功增量检查native session `agents/main/wire.jsonl`；rate limit/connection/provider错误分类。`kimiAcp.test.ts:14-76`含Kimi2.5.3修剪日志fixture、旧失败隔离、延迟半行写入；**未执行Kimi真机**。

`packages/provider-acp/src/server/AcpSessionRuntime.ts:97-179,2361-2375,2494-2544` initialize/authenticate、按能力load/resume、精确cwd/MCP/附加目录；无恢复则报错不偷偷session/new。`adapter.ts:1054-1148,1200-1238,13140`处理update/审批/配置。

文档漂移应保留：`docs/internals/03_providers.md:14-35`提generic无厂商分支，但Registry现实有Kimi等特例；rollback能力也可能是新session+应用历史，不是native截断。不能只抄能力布尔值。

其他协议：Claude `apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts:935-1008,1950-2120,2897-2981` 为SDK；Codex同目录`CodexAdapterV2.ts:2078-2152,8941-8956,9469-9572`为app-server；Pi `packages/provider-pi/src/server/{mcpInjection.ts:280-281,rpc.ts:231-232,340-427}`为RPC。不能给全部Agent套print argv。

## 手机与持久编排

`docs/internals/11_mobile-layout.md:13-42`、`apps/mobile/src/lib/layout.ts:9-11,104-135`：React Native shell统一compact/medium/expanded，考虑安全区/高度/hinge。`features/layout/workspace/workspace-detail-selection.ts:13-47,66-104`区分select替换与push；`features/threads/PendingApprovalCard.tsx:22-45,114-138`真实requestId/decision，失效callback禁用。

Agker响应式不是零，但不等于原生移动产品或跨设备实时审批。先补状态/授权/导航，CF不替代这些。

`apps/server/src/orchestration-v2/EventSink.ts:933-1032`将receipt/events/projection/outbox同事务提交再通知worker；Agker当前持久事件与任务原子状态机不能因此称已具有同等耐久编排。

## 整改顺序

1. 本轮：真实协议身份/终态、受限新驱动、任务关系、分区与缩放，见docs28—33。
2. 后续：认证与readiness、双向工具审批/问答、模型目录scope、登录身份管理。
3. 会话Inspector、独立草稿与连续导航、手机权限一致。
4. 独立daemon/接管和持久effect/outbox，先定合同再迁移，不能用更多Agent名字替代。
