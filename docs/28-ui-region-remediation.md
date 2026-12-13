> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# UI 分区与嵌入式主题整改

## 结论与证据边界

本轮只修改 `dist/style.css`、`dist/mobile.css`，新增 `tests/ui-region-boundaries.mjs` 和本文档。未修改应用 JS/HTML，未操作真实 NAS、模型、凭据、安装或卸载；未提交或推送。

最初在真实 Chromium 的 1100×650 正常浅色页面得到：主导航 `rgb(226,232,240)`，二级导航 `rgb(241,244,248)`，内容画布 `rgb(233,238,244)`，两条 1px 分界为 `rgb(182,192,205)`。因此，“现有源码桌面完全没有边框”并非已验证根因。

`forced-colors:active` 能使三个区域全部变成白底，但仍有黑色分界。现有全部颜色依赖 `light-dark()`，不支持该函数的嵌入式浏览器存在颜色声明失效风险。本轮消除这项兼容依赖；没有安装旧 Chromium，也不把当前浏览器通过等同于已在用户旧内核复现。用户原截图究竟来自旧资源、旧内核或系统配色，仍需以该设备的实际资源版本、计算样式、`CSS.supports('color','light-dark(white,black)')` 和 `matchMedia('(forced-colors: active)').matches` 核实。

初始证据在 `.tmp/ui-regions/before-computed.json` 及 `before-none-1100.png`、`before-active-1100.png`。

## 设计约束与实现

### 保留既有五配色，不添加第六套风格

保留赤陶、靛蓝、极夜、纸笺、柔紫的所有基础色值、字体、间距、断点、圆角设置和强调色。层级仍是“主导航 → 二级上下文 → 工作画布 → 编辑表面”，不是把每个内容块改为新卡片。

阅读了本地 `ui-design` 插件的 `theming-architecture.md`、`color-systems.md`，以及全局 frontend-design 指导，只静态读取，没有安装外部脚本或 MCP。使用其“基础色值 → 语义 token → 组件”的分层原则；本任务已有明确视觉约束，不重造字体或品牌。

同时核对本地 research-round2：

- Orca `src/shared/plugins/artifacts/plugin-theme-token-reference-doc.ts` 明确区分 `--sidebar-border`、`--worktree-sidebar-border`、`--worktree-sidebar-section-divider`。
- T3 Code `apps/web/src/index.css` 使用 sidebar、sidebar-control-surface 和独立 contrast-sidebar-border。

只借鉴区域职责分离，不复制其布局或引入其依赖。

### 兼容明暗解析

将 `light-dark(a,b)` 改为每个语义颜色对应的 `--*-light` / `--*-dark` 基础 token，共用一个解析模块：

1. 默认 light 基础值；
2. 显式 `data-mode='dark'` 使用 dark；
3. OS 暗色仅在 `data-mode!='light'` 时使用 dark；
4. 配色预览节点重新解析自己的基础值，保持预览与页面明暗一致；
5. 高对比只覆盖文字、边界及状态基础值，保留选中的强调色。

实际设置属性是 `data-mode`，不是另造 `data-theme`。显式用户设置始终优先于系统；不添加 JS、网络或样式注入。运行时声明不再依赖 `light-dark()`；测试有静态防回退断言。

### 区域、条目、表单

- `--region-border` / `--row-border` 引用已有 `--divider`，高对比自然继承其强化值。
- 主导航、上下文及 footer 使用区域边线；选中主导航除既有内阴影外另有真实 outline。
- Agent 清单有独立 surface、外框、标题表面和行分隔；最后一行不重复底边，长解释文字可换行。
- 设置正文使用表单 surface 与左右边界，设置行、状态行、配色预览和表单头尾统一使用条目分隔。
- 路由表格外框与标题表面明确分离。
- 新增任务分组按钮可换行且计数不受压缩，任务详情会话列表及 runId 文字合理分隔/换行。
- `mobile.css` 仅补 Agent 概要的移动端边距；未修改 VisualViewport、键盘、safe-area、抽屉定位、触控尺寸、焦点、resize 等行为。

### 强制颜色

保留系统强制配色行为，不使用 `forced-color-adjust:none` 抢夺用户配色。区域和行线显式使用 `CanvasText`，选中导航/会话以 `Highlight` outline 表示，resize 焦点也使用系统色。强制模式底色相同属于用户偏好，不能用自绘底色强行区分。

### 短桌面任务板行重叠

独立审查在 1100×650 发现多行任务板自动轨道被可用高度压缩，第一行卡片进入第二行标题区域。为 `.board` 增加 `grid-auto-rows:max-content; align-content:start`，由内容决定行高，保留原本局部滚动。新增 1100/1440/390、字号 1/1.3 的矩形不相交断言；审查者复验确认重叠消失。

## 真实浏览器验收

执行：

```bash
node .//tests/ui-region-boundaries.mjs
```

默认复用现有本地 Playwright 安装；可用 `AGKER_PLAYWRIGHT_MODULE`、`AGKER_TEST_BROWSER_EXECUTABLE`、`AGKER_TEST_PUBLIC`、`AGKER_TEST_ARTIFACT_DIR` 覆盖路径。脚本启动 loopback 内存 fixture、真实加载原应用、通过设置控件切换外观；拦截非 loopback 请求，finally 关闭 browser 和 fixture。

最终 **1159 项断言通过**：

- 1100×650、1440×900、390×844 × 五配色 × 明/暗 × 标准/高对比，60 个设置页截图与计算样式记录。
- 每张截图使用 PNG 实际像素验证主导航边线及两侧表面；桌面另验证上下文边线，不只断言 CSS token 存在。
- 五配色显式 light/dark 均覆盖相反 OS 偏好；system 分别跟随浅色和深色。
- 高对比文字 ≥7:1，主区域边线对各表面 ≥3:1；正常主区域文字 ≥4.5:1。
- 五配色×明暗的 Agent 清单、服务商新增表单、三种尺寸聊天页。聊天使用真实默认任务关联分组，无关联失败提示；不靠切项目分组掩盖 API 夹具错误。
- 两种尺寸×两种强制配色，验证真实边线像素、选中和焦点 outline，以及移动抽屉边线。
- 任务板短视口/大字号多行不重叠；键盘 resize 生效，mobile resize handle 隐藏。
- 无 Chromium pageerror、无外部请求。

截图、计算样式 JSON 位于 `.tmp/ui-region-boundaries/`，包括：

- `chat-terracotta-light-1100.png`
- `chat-catppuccin-dark-1440.png`
- `390-paper-light-standard.png`
- `agents-terracotta-light.png`
- `form-nord-dark.png`
- `forced-1100-light.png`
- `forced-mobile-drawer-dark.png`
- `tasks-1100-font-1.png`
- `computed-regions.json`

已实际打开代表性截图审查分界、底色、表格、表单、强制配色及任务板重叠修复。

既有回归也通过：

- `appearance-ui.mjs`：五配色明暗文字/控件对比、预览、缓存校验、顺序保存、回滚重试、系统/用户设置。
- `panel-resize.mjs`：15 项 pointer/keyboard/clamp/persistence/mobile/cleanup。
- `mobile-ui.mjs`：360/390/768 七页面、抽屉、字号1.3、VisualViewport 高度260/300/360、键盘与触控发送。
- `ui-accessibility.mjs`：42 项针对性无障碍检查。
- `ui-workbench.mjs`：61 项整合回归及既有 Markdown/feed/usability 检查。
- `task-conversation-ui.mjs`：实际任务/讨论/运行关联、390px讨论点击及关联失败重试。

独立 UI 审查报告83场景0失败，且独立确认任务板第一行结束后才开始第二行。旧嵌入式内核、用户原图所属页面资源、读屏器及完整 WCAG 审计不在上述已验证范围内。
