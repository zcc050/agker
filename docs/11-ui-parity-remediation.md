> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 11 · 工作台 UI 对比与首批整改

对照本机 `antumi-fork` 的 `DESIGN.md`、React renderer 与 Web 入口；本轮保留静态 ES 模块和 Rust 网关，不引入 Electron 或运行时 CDN。Antumi 的 Web 复用桌面 renderer，并非只有 `packages/web/src` 中几个文件。以下是功能和交互比较，不用代码行数计算完成率。

| 区域 | 原版证据（`packages/desktop/src/renderer/src` 下） | Agker 本轮落地 | 尚未对齐 |
|---|---|---|---|
| 导航与外观 | `App.tsx`、`components/Sidebar.tsx`、`components/SettingsPage.tsx`、`styles.css` | 三段式导航／上下文／主内容，任务按需打开检查抽屉。三套配色、浅深模式、密度、字号。设置通过 Rust API 持久化，保存失败回滚。 | 总览、收件箱、例程等入口与原版完整设置体系未移植；原版有五套配色。 |
| 会话组织 | `components/ConversationList.tsx`、`components/ChatContextMenu.tsx`、`components/SearchPalette.tsx` | 项目或时间分组、归档区、标题与正文搜索、菜单内重命名／归档／恢复／确认删除。运行中的会话由服务端拒绝删除。 | 置顶、分支、移交、分屏与全文命中高亮；时间分组目前仅今天／更早。 |
| 消息与输入 | `components/ChatMessageList.tsx`、`components/ChatComposer.tsx`、`components/ChatActivityStep.tsx` | Markdown 与本地清洗、紧凑工具行、断线补播、草稿、发送防重和 Markdown 导出。 | 附件、引用选择器、富 diff、完整过程项目、真实工具审批。 |
| 任务和团队 | `components/TaskBoard.tsx`、`components/TaskDetail.tsx`、`components/Squads.tsx`、`components/DiscussionView.tsx` | 六列对应后端任务状态机，抽屉查看依赖、事件、审批／重做／验收；保留顺序执行的团队页。 | 拖拽、图形依赖编辑、独立群聊和团队编排。 |
| 智能体、模型和工具 | `components/AgentProfiles.tsx`、`components/ModelProviderSettings.tsx`、`components/UtilityPanelDock.tsx` | 统一现有页面样式，保留安装／版本显示、单上游三种协议、文件浏览和只读 Git；加入安全 Markdown 预览。 | 多账号和多服务商绑定、智能体完整配置、PTY、Git 写操作与 worktree。网关实际版本和数据绝对路径没有可用接口，界面不编造。 |

实现入口：`dist/index.html`、`dist/style.css`、`dist/app.js`，新增 `dist/lib/{appearance,conversation-list,dialog}.js`；任务与工作区分别在 `dist/task-view.js`、`dist/workspace-view.js`。导航、操作和状态有文字；支持键盘焦点、Esc 关闭及系统减少动效偏好。外观色值按语义令牌定义，正文可读性不依赖颜色单独传达状态。

## 实际验收

- `node tests/ui-workbench.mjs`：本地 mock + 真实 Chromium **55 条断言通过**，包括七页在 1024／900／820px 无横向溢出，三种配色 × 两种明暗模式的文字对比度检查，以及 Markdown 和补播夹具。对比度检查不是完整 WCAG 或屏幕阅读器审计。
- `node tests/ui-real-gateway.mjs`：使用临时 SQLite 与固定 CLI 夹具，真实浏览器和 Rust 网关 **10 组通过**，覆盖搜索正文、改名、归档、确认删除、运行中拒绝删除，设置在网关重启后保留。任务另跑创建、改要求、提交计划、审批、运行、重做、重新审批、验收及刷新回读。
- 同一真实网关浏览器脚本通过 `AGKER_BIN` / `AGKER_TEST_PUBLIC` 再次针对 **0.1.9-2 解包二进制和包内资源**运行，退出 0。已查看 1440px、900px 和深色设置截图；也查看了包内程序生成的设置截图。
- 未测试真实 NAS、真实 Agent/供应商、联网安装，以及团队实际运行、文件保存和命令执行的 UI 端到端行为。不以 mock 结果或截图代替这些验收。
