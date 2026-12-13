> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# UI 分区独立审查（第 8 路）

## 结论

当前本地 Chromium 的 1100×650 页面不是全白：导航、上下文、工作画布、白色编辑面均可区分。不能将当前修订等同于用户截图版本，也不能声称已证明原截图的精确根因。

独立截图审查确实发现一项可复现缺陷：1100×650 任务板换为三列两行时，首行卡片内容伸入第二行标题。反馈后 CSS 独占作者修复了网格自动行尺寸；最终独立复验确认不再重叠。最终 93 场景中，采样文字对比度、区域横向溢出、任务跨行重叠、系统主题解析及键盘检查均无失败；这不是对所有元素/设备/旧浏览器的全面合规声明。

本审查只新增本测试和本文档，没有编辑生产 CSS/JS、没有连接 NAS、外部模型或真实账号，没有提交或推送。全部浏览器和本地 mock 在 finally 中关闭。

## 版本与证据

最终报告与截图目录：`/tmp/agker-region-review-1797126393365/`。

- `style.css` SHA256：`303066849d3ece76b3f6ed57bdccfc4cafdc38b9cf51a3075a3a22a9c7ac7920`
- `mobile.css` SHA256：`7c99458e83bd7dde17fb968e99f1e95e2bba99e7d3e874492e8f860fae6e8b05`
- `report.json` 记录全部资源哈希、浏览器采样值、case 名称和键盘结果。
- 测试对 CSS 与 JS 请求使用一次性内存冻结副本，避免作者同时写文件导致同一轮内部混版。顶层导航保留真实 loopback HTTP 响应；不能用 Playwright fulfill 导航伪装成本地连接，因为 Chromium 的 Local Network Access 检查会阻断这种导航后的 loopback WebSocket。

原始首次观察的 CSS 哈希为 `0ee15eb82427e8f63aa74710c87733f16049d3987117a9b695187b8c79a61fd9`，截图目录 `/tmp/agker-region-review-1797125820527/`。它已经具有分区底色；没有复现用户所述全白。

## 独立发现与修复复验

### 1. 任务板跨行重叠（已修复）

复现：1100×650，标准字号，打开任务页，等待六列状态的夹具卡片加载完成。三列布局折成两行，第二行“执行中”等标题横穿首行“查看详情”按钮及卡片底部。

- 失败截图：`/tmp/agker-region-review-1797126228535/desktop-panel-tasks.png`
- 失败版本 CSS：`0afdd4e7d161eb81f2c126a7428fdeae0d103258166e10accd41c748d368a0a7`
- 作者修复：对滚动网格明确使用内容驱动的自动行尺寸和起始对齐，避免剩余可用高度被自动网格行分配后内容溢出。
- 最终通过截图：`/tmp/agker-region-review-1797126393365/tasks-1100-font100.png`、`tasks-1100-font130.png`。
- 独立回归增加卡片与其他列标题矩形相交检查；1100/1440/360/390/820 × 字号 100%/130% 均无相交。

### 2. 强制颜色下选中态（旧版本风险，已改善）

最初截图中，主要依赖填充和 inset shadow 的选中导航失去结构标识。浏览器强制颜色会移除 shadow，不能把普通主题的彩色背景当作可靠状态提示。

最终截图 `forced-colors-desktop.png` 中，当前导航与当前会话均保留 2px 实线 outline，未选中导航不具有该 outline；测量 shadow 确为 none，验证不是依靠阴影假通过。

### 3. light-dark() 兼容风险（源码降级已改，不等于旧引擎实测）

初始 CSS 广泛使用 `light-dark()`，且没有 plain-color 降级路径。旧的嵌入式 WebView 若不能解析该函数，消费这些 token 的背景、文字和边框声明可能失效。这是实际兼容风险，但没有用户截图对应浏览器版本、所加载资源哈希和计算样式，不能认定它就是截图根因。

最终 CSS 使用 light/dark primitive 与显式主题解析，执行性源码中的 `light-dark(` 调用数为 0。已实测现代 Chromium 的 system/light/dark 组合，但本机没有旧 WebView，未做旧引擎实测。

## 外观、字号和面板判断

- 1100×650 浅色赤陶，导航背景 `rgb(226,232,240)`，上下文 `rgb(241,244,248)`，画布 `rgb(233,238,244)`，编辑面白色。是底色、页面标题、选中态和编辑表面的组合，不是只加一条 border。
- 正文 14px，默认页标题 22px，130% 时正文 18.2px、页标题 28.6px。中文实际字体由 CDP 报告为 Droid Sans Fallback；CSS 声明的是跨平台系统字体栈，没有下载外部字体。
- 字号 130% 的 360/390/768/820 页面未观察到横向溢出；输入区和 drawer 操作仍可用。360px 项目 label 可能因空间换行，属于可读但紧凑的形态，不应据此宣称所有移动端排版完美。
- 智能体表格、服务商卡片、设置表单已有可见容器/行边界，白色工作面与外部画布分离。任务页面的真实截图检查比仅测 scrollWidth 多发现了一个跨行缺陷，后续验收应继续保留截图和几何相交检查。
- 采样范围内最小文字对比度约 4.75:1；脚本仅检查列出的文字样本，不覆盖透明叠层、所有动态状态、所有按钮及图标的完整 WCAG 审计。

## 验证覆盖

最终自建测试：93 cases，0 findings，0 page errors。

- 桌面 1100×650 空态、会话、任务/团队/智能体/模型/工作区加载后截图。
- 五 palettes × light/dark，标准和高对比。
- 系统首选 light/dark × mode system/light/dark × 五 palettes，共 30 组合；验证主界面和局部配色预览使用正确 primitive。
- 额外设置反向 `data-theme`，确认不覆盖当前 `data-mode` 公共契约。
- 390px 五 palettes × light/dark；360/390/768/820 字号 130% 设置、会话和 drawer。
- 桌面 separator ArrowRight 从 240 增至 248，Home 重置；drawer Shift+Tab 焦点约束，Escape 后恢复 toggle 焦点。
- forced colors 桌面与 mobile、当前项 outline 与键盘焦点。
- 任务布局 1100/1440/360/390/820 × 字号 100%/130%。

既有测试也通过：`tests/appearance-ui.mjs` 和 `tests/mobile-ui.mjs`。后者覆盖所有七个导航页、touch target、drawer 焦点/关闭、嵌套对话框、模拟键盘导致的 VisualViewport 260/300/360 高度及发送。

## 复跑

```bash
AGKER_REGION_STRICT=1 \
node \
.//tests/ui-region-review.mjs
```

输出新的临时证据目录；`AGKER_TEST_ARTIFACT_DIR` 可指定目录。严格模式有测量 finding 时返回非零。脚本只启动自己的内存 mock，屏蔽非本轮 loopback origin 的 HTTP/WebSocket，不读取现有端点或真实账户。

## 后续窄范围移动视口修订复验

作者通知 `dist/lib/mobile.js` 增加 zoom 防线后，第 8 路再次只读检查该 guard 和新增 synthetic fixture，并独立运行 `tests/mobile-ui.mjs` 及严格区域矩阵，两者全部通过。

- 新区域报告：`/tmp/agker-region-review-1797126746462/report.json`，93 cases、0 findings、0 page errors。
- `lib/mobile.js` SHA256：`c0e9aaba73408ffd3b9aae3040939f318e0e9a5762c42ebffecce097943a1367`；CSS 哈希与前述最终版本相同。
- 合成 viewport 的 scale 2 / 1.25 / 0.8 resize、scroll 不再改变最近 scale=1 的 shell 几何或夺取输入焦点。
- 已压缩到 260px 的模拟键盘场景内 zoom 不再二次缩小 shell；返回 scale=1 后恢复 300px 高度和 18px 偏移；键盘关闭清除 compact 与偏移。
- 首次加载就处于 synthetic scale=2 时保持 CSS 100dvh，无缩放高度 token；回到 scale=1 的 360px 模拟键盘后恢复压缩逻辑。
- 原有字号 130%、键盘 360/300/260px、所有导航、drawer、touch target、发送用例均保留并通过。

这是 Chromium 中修改 VisualViewport 属性的浏览器合成回归，不是实际手机捏合或系统键盘实测。本次没有对生产文件作任何编辑。

## 仍不能证明的事

1. 用户原图加载的是哪版 HTML/CSS、浏览器/嵌入 WebView 版本、缓存或网关路径是否命中旧资源。
2. 旧 WebView 的实际渲染结果，以及真实手机 Safari/Android 键盘行为。
3. 对本地 mock 的成功不等于真实 Agent、模型连接、NAS 安装或实际业务流程验收成功。
