# Agker

面向 **fnOS / Linux 自托管**的多智能体工作台，Rust 后端 + 原生 ES Modules 前端。

**当前为开发候选，不是完整稳定产品。** 已实现持续会话、任务审批/验收、按任务组织会话、顺序智能体交接、多服务商模型发现与路由、工作区和 Agent 管理基础能力；真实 Agent 认证就绪、工具审批、独立 daemon 接管等仍有缺口。

- [开发交接与快速启动](DEVELOPMENT.md) — 接手者从这里开始
- [当前待办与贡献规则](CONTRIBUTING.md)
- [架构说明](docs/02-rust-architecture.md)
- [完整差距基线](docs/07-full-parity-baseline.md) — 不是已完成清单
- [协作使用说明](docs/24-collaboration-quickstart.md)
- [最近一轮验收及限制](docs/34-round2-integration-acceptance.md)
- [候选安装包](https://github.com/zcc050/agker/releases)

## 本地运行

要求 Linux、支持 Rust edition 2024 的当前 stable 工具链、C 编译工具（bundled SQLite）。Node 22+ 用于测试，浏览器测试另需 Playwright/Chromium；网关编译不需要 Node。

```bash
git clone https://github.com/zcc050/agker.git
cd agker
cargo build --locked -p agker-web
AGKER_HOST=127.0.0.1 AGKER_PORT=4780 \
  AGKER_HOME="$PWD/.local/agker" AGKER_PUBLIC="$PWD/dist" \
  ./target/debug/agker
```

打开 <http://127.0.0.1:4780>。首次使用 Agent 需要另行安装和配置；编译通过不代表已有账号可用。

```bash
bash scripts/verify.sh
# 依赖缓存就绪后可离线验证：
AGKER_OFFLINE=1 bash scripts/verify.sh
```

浏览器回归及 fnOS 打包见 [DEVELOPMENT.md](DEVELOPMENT.md)。`dist/` 在此项目中就是可编辑前端源码，不是应忽略的构建产物。

## 目录

| 路径 | 用途 |
|---|---|
| `crates/agker-web` | Axum 网关、RPC、会话/任务/协作执行 |
| `crates/agker-store` | SQLite、迁移、事件与工作流状态机 |
| `crates/agker-agents` | CLI 安装、模型路由、协议适配与原生 session |
| `crates/agker-agentd` | 工作区、后台命令等基础设施；非完整独立 daemon |
| `crates/agker-proxy` | 模型代理、协议与 SSE 转换 |
| `crates/agker-protocol` | 共享协议基础类型 |
| `dist/` | HTML / CSS / JS、第三方 Markdown 清洗库及其许可证 |
| `tests/`、`scripts/` | 浏览器、隔离网关、重启恢复与打包门禁 |
| `fpk/` | fnOS 生命周期、向导、资源和打包脚本 |
| `docs/` | 架构、竞品研究、历史整改与验收边界 |

## 安全边界

网关默认监听行为由环境变量决定，开发示例特意限制为 loopback。当前 `/session` token / same-origin 检查**不是完整用户或设备身份认证**，不要直接暴露公网。工作区路径保护也不等于 openat2 级竞态隔离。不要把真实密钥、会话数据、数据库或签名私钥提交到仓库。

## 源码与已发布包的关系

`main` 首次公开源码以 `0.1.11-1` 产品实现为基础，增加可移植构建/测试入口、公开交接文档及新绘制的几何图标。Rust 与业务前端源码保留原实现；**不是既有 FPK 的逐字节重现保证**。已发布 `v0.1.11-1` 标签原先仅有占位 README，不重写该标签；请以 `main` 获取可开发源码。不会上传运行数据、研究克隆、构建缓存或开发期代理插件。

## 许可与来源

项目遵循现有 Cargo 元数据声明的 **AGPL-3.0-or-later**，见 [LICENSE](LICENSE)。第三方文件保留各自许可，见 [NOTICE](NOTICE) 与 `dist/vendor/`。Antumi、Orca、T3 Code 是功能/协议研究参照，不代表官方背书或品牌授权。
