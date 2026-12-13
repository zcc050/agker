> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 17 · 模型路由浏览器验收（QA 交付）

> 口径：本报告只记录**本地真实网关 + 真实 Chromium + 确定性夹具**的验收结果。
> 夹具 CLI 不等于真实 Agent，假上游 HTTP 不等于真实供应商；没有真实凭据、真实模型推理或 NAS 验证。
> 合同见 `14-remediation-contract.md`。本报告为 `0.1.9-3` 当时的夹具验收快照；后续独立审查发现的未覆盖缺陷与整改见 `19-independent-integration-review.md`，本报告的全绿不等于免审或全产品完成。

## 1. 本轮新增与改动

| 文件 | 责任 | 说明 |
|---|---|---|
| `tests/model-routing-e2e.mjs` | 本 QA 新增 | 自启动真实 Rust 网关 + 真实 Chromium 的模型路由端到端验收；临时 `AGKER_HOME`、随机 loopback 端口、独立进程组，最后清理。 |
| `scripts/test-browser.sh` | 本 QA 追加 | 串行清单加入 `ui-accessibility`（其余项由主线维护，现含 `model-manager-ui`）。 |

未改动任何实现文件（`dist/**`、`crates/**`）。

### 运行方式

```bash
node tests/model-routing-e2e.mjs
```

支持 `AGKER_TEST_BINARY` 或 `AGKER_BIN`（默认 `target/debug/agker`）、`AGKER_TEST_PUBLIC`（包内前端资源）、`AGKER_TEST_ARTIFACT_DIR`；明确拒绝 `AGKER_TEST_URL`；启动前删除继承的 `ANTHROPIC_*`/`OPENAI_*`/`CODEX_*`/`AGKER_UPSTREAM_*`/代理环境变量。失败以非零退出向上传递。

## 2. 测试架构（真实与模拟分界）

- **真实**：Rust HTTP/WS 网关、SQLite 存储、浏览器 UI、RPC token 门禁、每回合隔离 loopback 代理、传给 CLI 的真实 argv/env、网关重启后的持久化。
- **模拟**：Agent CLI（`tests/model-routing-e2e.mjs` 运行时在临时目录生成的确定性脚本，不调用模型/工具）；上游供应商（本机 HTTP 假服务，仅实现 `/models` 与透传端点并记录认证头）。
- **关键设计**：夹具 CLI 会像真实客户端一样，用网关下发的 loopback lease token 向**每回合隔离代理**发起 Anthropic Messages / OpenAI Responses 请求；只有假上游收到**真实保存的服务商密钥与模型 ID**才算通过。因此验证的是网关→代理→上游的完整路由，而不是“环境变量写对了”。

## 3. 本轮验收结果

| 套件 | 结果 | 备注 |
|---|---|---|
| `tests/panel-resize.mjs` | **PASS 15 检查** | 拖动、键盘、范围、持久化、手机窄屏、清理 |
| `tests/ui-workbench.mjs` | **PASS 61 断言** | 本地 mock + 真实 Chromium；覆盖会话/任务/主题/模型/工作区 |
| `tests/model-manager-ui.mjs` | **PASS 37 断言** | 服务商 CRUD、凭据脱敏、Agent 路由、故障回退组件夹具 |
| `tests/ui-accessibility.mjs` | **PASS 40 断言** | 定向键盘/回流，不等于完整 WCAG |
| `tests/ui-real-gateway.mjs` | **PASS 10 组** | 浏览器→真实本地 Rust 网关/SQLite；Agent 为确定性 fixture |
| `tests/model-routing-e2e.mjs` | **PASS 81 断言** | 真实 debug 网关 + 真实 Chromium + 每回合隔离代理；假上游确收真实保存的密钥与模型 |
| `tests/restart-recovery.mjs` | **PASS 3 场景** | 真实进程强制重启/恢复闭环；任务 Agent 仅 fixture |
| 全量串行 `scripts/test-browser.sh` | **PASS，exit 0** | `/tmp/agker-browser-gates-3iPdwB`，包含上述所有项 |

同轮 Rust `cargo test --workspace --locked --offline` **194 项通过**（agentd17、agents37、proxy44、store77、web19）；strict Clippy 与 `-D warnings` 通过。`test-package-lifecycle.py` 对新 FPK 也通过（见下）。

`model-routing-e2e` 覆盖断言组：

1. 服务商列表/新增/脱敏：卡片与 `hasKey`，DOM/localStorage/服务端→浏览器 WS 帧均无密钥；
2. 每服务商独立发现：Anthropic 用 `x-api-key`、OpenAI 用 Bearer，均为已保存密钥；
3. 编辑留空 apiKey 保留旧密钥，再次发现仍用旧密钥；
4. 发现失败显示安全错误（上游错误体密钥不外泄），仍可手动填写模型 ID 并保存路由；
5. 同一服务商可分别绑定 Claude/Codex 且模型不同，网关持久化两条路由；
6. 协议不兼容（Codex + Anthropic）被拒，原 Codex 路由保持不变；
7. 刷新页面后服务商/路由保留，密钥不回显；
8. `provider.save/delete/models`、`agentModels.set` 缺失或错误 token 均 `-32010`，且不改变状态；
9. Claude 首轮：CLI 只拿到 loopback 地址与 lease token，代理以真实密钥/模型访问假上游；第二轮 `--resume` 同一原生会话；
10. Codex 轮：argv 选中 `model_provider="agker"`/`wire_api="responses"`，密钥仅经环境引用，代理以真实密钥/模型访问假上游；第二轮恢复原生 thread；
11. 切换 Claude 路由后新回合不复用旧原生会话，并以新模型访问上游；
12. 停用服务商后新回合失败且**不回落原生凭据**、不启动 Agent 进程；停用服务商发现被安全拒绝；
13. 被路由引用的服务商删除被拒；清除路由后可删除；
14. 网关重启后路由与服务商密钥标记保留；浏览器无异常。

## 4. 本批次发现与处理

- `agentModels.*` 曾缺失于 `dist/app.js` 的 token 注入正则，导致路由读写 `-32010`；已由 UI 负责人在 READY 前修复，本轮复测通过。
- 另有若干失败源于**测试自身竞态**（旧状态文本、切会话时消息计数、夹具把已带 `/v1` 的地址再拼 `/v1`），已在测试内修正，未改动实现。
- 未发现需要在此报告重复记录的实现缺陷。

## 5. 明确未覆盖（不得据本报告宣称）

- 真实 Codex 运行时：只验证了 Codex 启动适配（argv/env/代理路径），没有真实 Codex CLI 回合。
- 真实供应商与真实模型推理：全部为本地假上游；未使用真实密钥或网络供应商。
- 真实 NAS 新版本部署、真实库升级、真实 Agent 登录/工具回合。

## 6. 主线最终包复验与部署状态

- 最终本地候选：`deliver/agker-0.1.9-3-x86.fpk`，5,251,972 字节；未签名，仅供本地安装测试。
- SHA256：`f09be3061bc46b0f8bd65331460dbacf3f7bba37d9bbcf46727c7637e09b1878`。
- 将 FPK 的 `app.tgz` 解包到自建临时目录，用**包内 release 二进制与带版本戳前端**完整执行 `scripts/test-browser.sh`，全部 exit 0。产物：`/tmp/agker-browser-gates-W3f8kJ`；模型路由仍为 81/81。
- 包生命周期检查通过：preinstall、start/status、幂等、stop、数据/npm 保留、升级备份、端口保留、busy lock、陈旧 PID、扁平目录复用、冲突拒绝、卸载保留，以及包内二进制强制重启恢复。
- 已上传到授权 NAS：`<NAS_PRIVATE_UPLOAD_DIR>/agker-0.1.9-3-x86.fpk`。应用中心预检确认 `installed=true`、现有 `0.1.9-2`、`canUpgrade=true`；新包版本 `0.1.9-3`，端口维持 `4790`。
- **没有启动安装任务**：预检明确 `signature_missing` / `requiresConfirmation=true`；浏览器访问应用中心落到登录页，无已登录会话。未绕过签名确认、未卸载、未改系统配置。远端最后核实仍运行 `0.1.9-2`。
- 部署任务 #21 保持未完成；不能把本地门禁或上传成功写成 NAS 新版已安装。
