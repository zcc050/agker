> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 功能对齐与里程碑（全量对齐，安全/多租户可后置）

保留范围（按你的选择）：**核心工作台 + 周边能力 + 模型接入**；安全与多租户不作为首版门槛（设计留接口）。

## 功能清单（验收口径）

- 核心：会话/消息流、任务看板（含委派、审批、验收）、团队与群聊、定时/例程、后台命令与子 Agent、Git/终端/文件、端口面板。
- Agent：检测、一键安装/升级/卸载、登录状态、MCP、技能库、Agent 配置与头像。
- 模型：服务商（anthropic / openai-responses / openai-chat / gemini）、默认 magpie、用量与额度、代理。
- 周边：手机端（bridge 配对）、中转、Slack/飞书/钉钉渠道、知识库、插件（含自绘页）、通知。
- 去掉：Electron 桌面专属（内置浏览器、系统文件对话框、自动更新、角标、壁纸、宠物、语音）——Web 版明确不支持，不设入口。

## 里程碑

| 里程碑 | 内容 | 验收 |
| --- | --- | --- |
| M0 骨架 | cargo workspace、protocol、store+迁移、axum `/health` `/session` `/rpc` 回显、静态托管、Antumi→Agker 迁移 | 本地 `cargo test`、`cargo run -- serve` 打开页面 |
| M1 会话与 Agent | 会话 CRUD、消息流、agentd 起 Claude Code（先支持 1 个 Agent）、事件流 | 真机发一条消息拿到回复 |
| M2 任务与团队 | 任务看板、委派、审批、团队/群聊 | 建任务→执行→验收全链路 |
| M3 模型接入 | provider 注入四协议、magpie 默认、额度/用量 | Claude Code 走 magpie 回复；Codex 走 openai-responses |
| M4 周边 | 手机 bridge、渠道、知识库、插件与自绘页、通知 | 手机连上、插件页可开 |
| M5 打包 | agker fpk（生命周期/迁移/升级）、安装到隔离测试 NAS | 全新安装 + 升级 + 数据迁移通过 |
