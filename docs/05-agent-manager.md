> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# Agent Manager（参考 ekko-studio 的做法）

ekko-studio 的关键设计（只抄这部分，其它功能不参照）：

1. **统一 Agent 目录 + Agent Manager**：每个 Agent 一份定义（安装方式、可执行名、传输方式、能力），由 Studio 管理 `npm install -g` / 升级 / 卸载；桌面与 Docker 内置自家 Agent。
2. **两种模式**：
   - **Scoped（默认）**：为每个会话生成隔离配置目录（`*_HOME`/`*_CONFIG_DIR`），把 Studio 的服务商/模型注入进去；agent 文件里**只放本地代理 token**，上游真实密钥留在服务端。
   - **Global**：沿用 CLI 自己的登录与配置，不注入。
3. **本地协议代理**：服务端跑一个网关，同时提供 Chat Completions / Responses / Anthropic Messages 三种入口，按上游能力翻译（含流式与工具调用）。这就是"Claude Code 也能随便用模型"的原因——Claude Code 始终说 Anthropic 协议，代理把它翻译到任意上游。
4. **按 Agent 的注入方式**（ekko 实测）：

| Runtime | 注入 | 协议 |
| --- | --- | --- |
| Claude Code | `ANTHROPIC_BASE_URL` + token（scoped settings 目录） | Anthropic |
| Codex | `-c model_providers.*`（base_url + wire_api=responses） | Responses |
| OpenCode | `OPENCODE_CONFIG_CONTENT` 的 provider 段 | Chat/Responses/Anthropic |
| Qwen/Kimi/CodeBuddy/Copilot/ZCode | 各自 HOME/配置目录 + 显式模型参数 | 多为 Anthropic |
| Qoder | 仅 Global（官方禁止手改配置） | 原生账号 |

5. **安装来源**：npm 包为主；ZCode 等桌面应用做路径探测；不安装同名的第三方包。

## 映射到 Agker

- `agker-agents` 模块：catalog（id、安装方式、可执行名、传输、支持的 wire、scoped 配置方式）+ installer（npm 私有前缀、版本检测、卸载）。
- `agker-proxy`：本地三协议网关。默认**先探测 magpie（127.0.0.1:3425）并用它**；如果没装 magpie，或用户要自带上游，则用内置代理直接对接 provider（Anthropic/OpenAI/Gemini）。
- 会话级隔离目录：`~/.agker/sessions/<id>/homes/<agent>/`，每次启动注入；退出不污染全局配置。
- 模型选择：会话里选 provider/model；scoped 模式下写入注入；global 模式不写。
- 失败提示：安装失败、未登录、上游不可用分别给出可操作文案（不再出现"需要 pnpm"这类内部原因）。
