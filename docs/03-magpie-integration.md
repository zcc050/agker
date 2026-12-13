> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# magpie 接入（默认第三方模型来源）

magpie（yetone/magpie）在 `http://127.0.0.1:3425/v1` 起一个本地网关，**同时说三种协议**：OpenAI Chat Completions、OpenAI Responses、Anthropic Messages，并把请求转发到任意厂商/订阅，带额度用尽自动切换。这正好覆盖 Agker 需要给每个 Agent 注入的 wire。

## 默认行为

1. 启动时探测 magpie 网关：`GET http://127.0.0.1:3425/v1/models`（超时 1s，可配 `AGKER_MAGPIE_URL`）。
2. 可达则自动创建内置服务商 `magpie`：
   - anthropic 端点：`http://127.0.0.1:3425`（Claude Code 走 `/v1/messages`）
   - openai-responses / openai-chat 端点：`http://127.0.0.1:3425/v1`
   - 无需 key（magpie 管理凭据），也不落盘任何厂商 key。
3. 模型列表取自 magpie 的 `/v1/models`（失败时缓存上次结果；再失败用内置常见模型兜底）。
4. 默认把所有兼容 Agent（claude/codex/opencode/pi/dsh/zcode/antigravity）绑定到 `magpie`；用户可随时在「服务商」里换回官方账号或其它自定义服务商。
5. magpie 不可达时：不阻塞启动，服务商列表现为“未连接”，Agent 仍可用自己的账号；设置页给出“安装/启动 magpie”的说明与探测按钮。

## 与现有 provider 模型的关系

- magpie 只是又一个 `ProviderWire` 组合的 provider 实现，复用现有注入路径（Claude `ANTHROPIC_BASE_URL`、Codex `-c model_providers.*`、OpenCode `OPENCODE_CONFIG_CONTENT`、Antigravity gemini relay）。
- 用户在「服务商」里手动添加的自定义服务商优先级高于默认 `magpie`；删除即回落到默认。

## 需要验证的点（实现时）

- `/v1/models` 的真实响应结构与模型命名（`provider/model` 形式？）。
- Anthropic 端点路径是否就是 `http://127.0.0.1:3425`（由 magpie 补 `/v1/messages`）。
- 多账号/路由组在模型列表里如何体现（是否需要读取 magpie 配置 `~/.config/magpie` 补全）。

## 调研结论：Alma 与 ekko

- **Alma**（alma.now，源码未公开，仅 releases）：官方定位是"**magpie 的 GUI 客户端**"（herdr）。也就是说 magpie 负责"池化所有订阅/密钥 + 三协议网关"，Alma 只做界面与 agent 配置切换。**Agker 采用同一分工**：不重造池化与翻译，默认把 magpie 当后端；Agker 自己做工作台（会话/任务/团队）。
- **ekko-studio**（参考其 Agent Manager，其它功能不抄）：每个 Agent 一份定义（安装命令、可执行名、传输方式、scoped 配置方式），Studio 统一安装/升级/卸载；会话用**隔离的 HOME/配置目录**，把 Studio 服务商注入进去，agent 文件里只放**本地代理 token**；服务端代理同时提供 Chat Completions / Responses / Anthropic Messages 三种入口——这正是"Claude Code 也能随便用任意模型"的实现方式。

## 落到 Agker 的硬性要求（你的验收点）

1. **所有 Agent 必须能连上模型**：默认启用 magpie；magpie 不在时，由 `agker-proxy` 用内置三协议网关直接对接用户自带的第三方 key。任何 Agent 不允许出现"装着但不能用"。
2. Claude Code 等只认单一协议的 CLI，一律指向 Agker 本地代理（Anthropic 入口），由代理翻译到所选上游。
3. 安装/升级/卸载统一在 Agent Manager；失败的提示必须是"可操作原因"（未安装/未登录/上游不可用），不许暴露 pnpm 之类的内部细节。
