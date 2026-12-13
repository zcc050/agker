> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# UI 结构与可访问性说明

本文件记录 2026-12-12 前端结构 delegate 的交付范围与集成后的 UI 验收边界。结构语义在 `dist/index.html`，视觉层在 `dist/style.css`，模型管理运行时由 `dist/app.js` 与 `dist/lib/model-manager.js` 接线。

## 结构约定

- 页面只有一个主工作区标题：`#workbench-heading`，挂在 `#main-content` 上；各功能页使用自己的 `h2` 标题。
- `.work-rail` 是工作区导航 landmark，保留既有 `tab-*` 按钮 ID，并为每个按钮声明对应的 `view-*` 控制区域。
- `#context-pane` 是当前工作区上下文 landmark。会话上下文使用 `#conversation-list-heading`，其他页面上下文使用既有 `#section-title` 和 `#section-description`。
- 页面首个可聚焦元素是 `.skip-link`，指向 `#main-content`；主内容设置 `tabindex="-1"`，跳转后可继续按既有视觉顺序操作。
- 会话消息和团队协作记录使用 `role="log"`、可见标签和 `tabindex="0"`，保留原来的实时更新属性。
- 团队页只增加语义分组：`团队配置`、`当前协作`、创建团队表单和发送任务表单。没有新增未经实现的操作。
- 模型页只保留清晰标题、说明和 `<div id="model-manager"></div>` 挂载点；旧 provider form ID 不再由 HTML 持有，由 module implementer 负责迁移运行时内容和事件。

## 保留的运行约定

- `/style.css?v=20261212ui1` 和 `/app.js?v=20261212ui1` 入口未改动。
- 既有导航按钮、上下文切换按钮、会话列表、消息区、任务板、团队、Agent、工作区、设置和主题控制 ID 未重命名。
- 结构未增加死按钮或假状态；模型管理器现由运行时模块填充，并提供 provider 实例与路由交互。

## 本轮实际检查

- 已读取本地插件指令：
  - `.claude/plugins/ui-design/skills/design-system-patterns/SKILL.md`
  - `.claude/plugins/ui-design/skills/responsive-design/SKILL.md`
- `bash -n scripts/verify.sh` 通过。
- `python3 -I scripts/check-inline-js.py dist tests` 当前通过：3 个 inline script block；`node --check` 覆盖 dist/tests JS 模块。
- 结构 delegate 的隔离 Chromium 测试在 1440/820/390 px 覆盖 landmark、导航/视图 ID、ARIA 引用、skip link 与初始布局；该初始测试有意以空 `app.js` 隔离结构阶段，**不能单独作为完整交互结论**。
- 集成门禁 `scripts/test-browser.sh` 本轮真实 Chromium 报告：侧栏调节 15 项、工作台 UI 61 项、定向可访问性 40 项通过；更重要的是通过了既有任务 UI/真实本地 Rust 网关浏览器用例。这些结果分别覆盖侧栏、导航、会话搜索/改名/归档/删除、任务审批、主题持久化、模型发现与路由保存、工作区预览/只读 Git、Agent 版本、移动端与错误/焦点处理。
- 历史第一轮门禁的模型路由 E2E 曾有 9 个失败，包括提示匹配、卡片定位和后续级联断言；测试竞态修正后，源码及 `0.1.9-3` 包内二进制/带戳前端的完整串行门禁均 exit 0，路由 E2E 为 81/81。详细记录见 `17-acceptance-report.md`；这只证明 fixture CLI/假供应商路由链，不是实际模型推理。
- 本轮均使用本地 Chromium + 隔离 fake provider/fixture Agent，不连接真实供应商或 NAS。A11y 自动化不是完整 WCAG 合规、屏幕阅读器或用户研究验证。
- 未运行真实 NAS、真实供应商、真实密钥或系统网络；本轮没有启动外部服务，也没有修改全局配置。Chromium 测试结束后已关闭。
