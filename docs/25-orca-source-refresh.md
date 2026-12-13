> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 25 · Orca 刷新源码对照（2026-12-13）

> 主线汇编研究者 1 号的源码证据。研究者未写文件；完整研究正文已交回。本文件不是运行竞品或 fnOS 真机验收。旧 docs/16、20 不能当当前源码事实。

## 固定来源

- Remote：https://github.com/zcc050/orca.git
- 本地：`agker/.tmp/research-round2/orca`。
- main：`402c22c7463caa02686e80388ef93273cf6d4fd4`。
- Commit 时间：2026-12-13T10:22:40+09:00。
- `git clone --filter=blob:none` 新目录；研究结束工作树无修改。
- MIT（LICENSE:1-21），Copyright © 2026 Lovecast Inc.。本轮不复制其品牌素材。
- 未运行仓库脚本、安装依赖、启动竞品、调用模型或操作 NAS。

以下 Orca 路径相对固定源码根；文件行号固定于上述 commit。

## 实际差别与本轮决策

| 方向 | Orca 源码证据 | Agker 决策 |
|---|---|---|
| task/workspace | `src/shared/worktree/types.ts:95-133,173-176` 的 repo/project/host、linkedItems、多仓库taskFolder；`src/renderer/src/components/task-page/use-task-page-workspace-actions.ts:25-70` 重开已有附件workspace | Agker业务任务不是外部issue附件，也不强制等于worktree。保留task→attempt→conversation |
| 会话身份 | `src/shared/agent-session/lifecycle/agent-session-record.ts:62-68,97-176` location、provider、accountHome、handle chain、fork lineage与lease；`src/shared/agent-session/agent-session-wire.ts:343-361` mutation ID/fingerprint/fence | 不用标题或最后指针推断归属；任务详情保留全部执行与显式讨论 |
| 分区 | `src/renderer/src/app-shell/AppWorkspaceShell.tsx:233-281,305-370` rail/list/main/right；`src/renderer/src/assets/main.css:1821-1849,2224-2272` frame/card与命中线；`NativeChatSurface.tsx:48-68` 尺寸containment | 强化rail/context/canvas/editor职责，保留滚动归属、最小宽度和五主题；不仅刷背景色 |
| 消息宽度 | `src/renderer/src/components/native-chat/NativeChatTranscriptColumn.tsx:19-24` transcript/composer共宽 | 不以视觉相似替代交互验收；以本轮截图/几何断言验证 |
| 模型目录 | `src/main/native-chat/agent-model-catalog/agent-model-catalog-fingerprint.ts:12-73` agent/account/WSL/folder；`agent-model-catalog-inputs.ts:37-43,75-101` 旧scope失效及迟到请求丢弃 | 不把代理/models目录当每Agent通用；第三方route维持已支持范围 |
| 手机 | `mobile/README.md:1-8,72-79` RN companion；`mobile/src/platform/keyboard/keyboard-occlusion.web.ts:10-21,43-71` scale!=1不当键盘 | 本轮补Agker visualViewport缩放guard，并明确synthetic浏览器fixture不是设备实测 |
| 连接权限 | `src/renderer/src/web/pairing/WebConnect.tsx:57-94` mobile scope不可当完整web，HTTPS不能连plain ws | 不把CF中转等同设备认证，不新开公网 |

## 驱动不是统一 print 模板

注册入口：`src/main/runtime/agent-session/installation/structured-agent-runtime-registrations.ts:61-292`。

- Claude SDK：`src/main/claude/claude-stream-json-connection.ts:97-123`，异步用户输入/权限/dialog。
- Codex app-server：`src/main/codex/structured/launch/codex-structured-launch-resolution.ts:231`、`src/main/codex/app-server/codex-app-server-handshake.ts:4-23`、`src/main/codex/structured/threads/codex-structured-thread-open.ts:118-152,225-230`。
- OpenCode 1/2 在 **Orca走ACP**：`src/main/acp/launch/acp-launch-registry.ts:97-146`；最低线 `acp-minimum-versions.ts:1-6` 为1.18.31/2.0.14。不能混同T3的native双代协议。
- Kimi：`src/main/kimi/kimi-acp-launch-spec.ts:13-49`，`kimi acp`，最低2.5.0，精确native ID。
- Gemini/CodeBuddy/Qwen：各 `*-acp-launch-spec.ts`，分别为 `--acp` 的独立最低版本与权限参数；不能把支持者名录直接移植成Agker能力。
- Pi：`src/main/pi/rpc/launch/rpc-launch.ts:134-146,188-204`，`--mode rpc`；不是ACP。
- DSH：`src/main/dsh/dsh-acp-launch-spec.ts:108-149` 专用server，不是猜dsh-tui。

ACP transport：`src/main/acp/transport/acp-json-rpc-peer.ts:109-178`；握手/恢复：`src/main/acp/protocol/acp-session-runtime.ts:95-224` 与 `acp-session-setup.ts:149-207`。包含NDJSON、ID、pending、initialize、new/load/resume、cancel/model/mode，不是stdout JSON提取器。

Agker本轮新增的是OpenCode/Kimi **受限ACP客户端**，不宣称完全等价；精确边界见 [29](29-agent-driver-expansion.md)、[33](33-agent-adapter-independent-review.md)。既有Claude/Codex/Gemini、持续事件、任务审批不是从零补造。

## 验收与仍有差距

本轮实现与独立测试见docs28—33：全部task attempt、missing历史、讨论不授执行、普通会话、桌面边界与手机缩放。真实驱动账号登录、工具权限UI、独立daemon接管、已保存profile、跨设备授权仍不等价于Orca。没有启动Orca，故源码组件组合不能称像素或设备兼容验收。
