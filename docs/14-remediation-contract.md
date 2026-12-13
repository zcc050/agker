> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 本轮实施合同（2026-12-12）

## 用户目标与验收

- 界面有明确的导航、上下文、工作内容分区，保持统一设计，不拼五套视觉风格。
- 能保存多个服务商、发现其模型；发现失败仍可手动填写模型 ID。
- 给支持的智能体分别保存 provider/model；刷新不丢失，实际执行走对应路由；切路由不串用原生会话。
- B站、抖音等社区材料仅做线索；视频标题不等于功能已验证。用源码/官方文档复核。
- 不碰真实密钥、NAS、系统网络，不提交或推送。真实供应商验证与模拟验收分开记录。

## 前端五人文件边界

1. frontend-design：dist/style.css；统一颜色、排版、分区和模型管理组件状态。
2. ui-design：dist/index.html；保持现有 JS 所需 ID；models 区改为标题 + `<div id="model-manager"></div>`。保持 app.js/stylesheet 入口，版本缓存后由集成人员统一更新。
3. frontend-mobile-security：dist/app.js + 新 dist/lib/model-manager.js；实现模型管理、路由绑定，移除旧表单硬引用，不改 HTML/CSS。
4. frontend-mobile-development：dist/conversation-feed.js + dist/message-view.js；会话状态和消息交互，保留接口，不修改 app.js。
5. accessibility-compliance：dist/task-view.js + dist/workspace-view.js；键盘焦点、错误状态、加载锁、语义；独立 tests/ui-accessibility.mjs。

插件是已审阅的本地静态指令包，不启用远端 MCP/hook，不需要上传项目到设计 SaaS。所有人实际 Read 对应插件指令并在报告列出路径。不得谎称调用了不可用的插件工具。

## RPC 合同

- provider.list {} -> redacted provider[]
- provider.save {id?,name,baseUrl,upstreamKind,apiKey,enabled} -> redacted provider
- provider.delete {id} -> success；被路由引用时拒绝，用户先清路由。
- provider.models {id} -> [{id,name}]；失败给安全错误，允许手填。
- agentModels.get {} -> [{agent,providerId,modelId}]
- agentModels.set {agent,providerId,modelId} -> route；providerId 空串清除。
- provider DTO camelCase：id/name/baseUrl/upstreamKind/enabled/hasKey；不含密钥或密钥片段。
- 支持上游 openai_chat/openai_responses/anthropic；route 仅 Claude/Codex（按现有 capabilities 验证）；Gemini 的第三方路由未支持时明确禁用。
- 所有写操作和发现操作须 token 校验，服务端保存 secret；空 API key 保留旧值。

## 后端边界及本轮实现

- `crates/agker-store/src/model_routing.rs` 已接入 Store schema：provider/API key 私有保存，API DTO 只回 `id/name/baseUrl/upstreamKind/enabled/hasKey`；旧 provider setting 仅迁移一次，不推断模型路由；写操作使用立即事务。
- `crates/agker-proxy/src/catalog.rs` 按连接实例做模型发现，限制超时与响应大小、不跟随重定向；解析错误不回传上游响应正文/密钥。
- `provider.list/save/delete/models`、`agentModels.get/set`、`provider.routingStatus` 已在 `crates/agker-web/src/main.rs` 接通。模型发现复制 credential 后释放数据库锁再请求；每个网络写/敏感端点均要求会话 token。
- 聊天、任务和 squad 统一解析环境固定、显式覆盖、Agent 路由、迁移默认 profile、原生能力的优先级。已保存的路由若失效/禁用/不兼容则失败关闭，不回退到私人原生凭据。
- 独立复核补强：旧 `provider.*` 只在首次迁移时导入并记录默认 profile ID，之后执行只读取该 profile；停用/删除后失败关闭。已带旧 v1 迁移标记但未记录原 profile ID 的库返回 unbound，要求显式绑定，不根据名称猜测原 ID。干净库保持原生，后写旧设置不能创设默认连接。`provider.routingStatus.legacyDefault` 为 null 或 `{providerId,state:enabled|disabled|missing|unbound}`；页面据此解释未绑定/清除路由的真实后果。旧 `provider.set` 校验 token 后拒绝并提示改用 `provider.save` / `agentModels.set`，共享代理仅接受环境固定上游。
- 并发回合使用独立的本地 token 隔离代理，不改共享全局 provider 配置。上游执行证据要从实际请求验证，不能只看 CLI argv。
- 每会话持久上下文 scope 隔离：相同 binding 连续回合可续接；任何 binding 变化创建新 native context；A→B→A 不恢复 A1，以免上下文跳过 B；仅修改 provider 名称等展示元数据不换 binding。

## 验收口径

- 本轮 Rust 离线工作区测试与 Clippy 已由集成代理报告通过：`cargo fmt --all`；`cargo test --workspace --locked --offline`；`cargo clippy --workspace --all-targets --all-features --locked --offline -- -D warnings`。集成回归后需在本文件附真实命令、结果，不将模拟供应商等同真实模型。
- 真实 Chromium 与本地 Rust 网关测试（provider CRUD/发现、双 Agent 路由、重启持久化、密钥不回传、失败隔离、真实隔离代理到假供应商）必须通过后才能判定代码级闭环；这里只证明路由机制，不证明真实供应商推理。
- 插件/MCP/技能/附件/手机/渠道、worktree、调度等其余全量对齐项目仍在 `docs/07/12` 跟踪，本轮不宣称完成。真实 NAS 安装升级另受部署任务阻塞，不含于本地验收。
