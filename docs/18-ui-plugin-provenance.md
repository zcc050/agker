> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 本轮前端插件来源与使用边界

日期：2026-12-12。用户要求前端使用五名子代理、分别使用不同插件。这里的“使用”指读取设计/开发指令并落实到代码与验收，不代表五种插件附带的外部工具均已安装或调用。

## 五路职责

| 指令包 | 代码职责 | 使用形态 |
| --- | --- | --- |
| frontend-design | `dist/style.css`：统一分区、颜色、排版、模型管理组件 | 已有设计插件，由对应代理报告实际读取位置 |
| ui-design | `dist/index.html`：导航、上下文、主内容区语义与信息层级 | 项目本地审阅指令包 |
| frontend-mobile-security | `dist/app.js`、`dist/lib/model-manager.js`：服务商与模型/Agent 路由 | 项目本地审阅指令包 |
| frontend-mobile-development | `dist/conversation-feed.js`、`dist/message-view.js`：会话恢复和消息交互 | 项目本地审阅指令包 |
| accessibility-compliance | `dist/task-view.js`、`dist/workspace-view.js`：焦点、错误、加载状态 | 项目本地审阅指令包 |

主线统一接口与设计，不拼接五套互不相容的视觉。插件与代码分工不是功能完成证据；具体结果以实际测试记录为准。

公开源码不打包这些开发期代理指令插件；下列本地路径仅作历史来源记录，不是构建依赖。

## 新补充的四个包

- 来源：<https://github.com/wshobson/agents>
- 固定 revision：`f5d8faa5170b377dd9d4dacf3e16a7de6c4aef0f`。
- 位置：`.claude/plugins/{ui-design,frontend-mobile-security,frontend-mobile-development,accessibility-compliance}`。
- 完整文件 SHA256：`.claude/plugins/reviewed-manifest.json`。
- 上游许可证保留在 `.claude/plugins/LICENSE-wshobson-agents`。
- 主线复核：4 个包共 81 个文件，均与 manifest 固定 SHA256 一致。
- 没有修改全局插件注册、权限配置、系统网络或 MCP 设置；没有启用其中的远程 MCP、hook、自动执行脚本。
- 没有将私有代码、项目路径、凭据发送给设计 SaaS；抓取外部仓库仅用于读取公开插件。
- 不声称这些本地包已被宿主插件管理器注册；本轮通过显式读取其静态指令使用。

## 可调侧栏

社区教程提出的分屏布局经 Orca 官方首页 `Split Anything` 段落核实。本轮主线新增的是**上下文侧栏宽度调整**，不是完整任意分屏框架：

- 鼠标拖动、方向键/Shift 方向键、Home 默认宽度、End 上限。
- 192–440px，并根据视口保留主工作区空间。
- 只在浏览器 localStorage 保存数值偏好；窄屏不应用桌面宽度。
- 存储被禁仍可使用；销毁可清理监听与控件。
- `tests/panel-resize.mjs` 实际 Chromium 15 项检查通过；这是组件回归，不替代最终页面集成验收。

官方来源：<https://orca.dev/>。社区对照与其他特色功能见本轮专门对比报告。视频里的宣传数字不当作产品验收依据。
