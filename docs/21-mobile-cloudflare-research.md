> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 21 · 手机工作台与 Cloudflare 访问方案增量研究

> 调研日期：2026-12-13。承接 docs/16、docs/19，不重复一般功能矩阵。以下分别标注官方文档、源码证据、建议及未实测范围。本轮没有运行竞品、操作 Cloudflare 账号或资源、部署公网端点、上传项目数据、访问 NAS 或使用真实凭据。

## 1. 决策摘要

1. **本轮优先完善现有响应式 Web，下一阶段再补 PWA，暂不另开原生客户端。** 手机首先解决看进度、找待处理事项、发消息、处理已具备的任务审批/验收，而非把桌面终端和设置页缩小。
2. **连接方式先复用用户已有私网路径，后考虑 managed Tunnel + Access。** 两者都不能替代应用自身设备身份、权限和吊销。
3. **不能把现有 `/session` 直接暴露后称为安全远程访问。** 它只做 Origin/Host 检查，无 Origin 的请求仍可取得全局 token；源码已经明确注明这不是设备认证。
4. **自定义 Workers + Durable Objects 加密中转属于后续独立工程。** 可以借鉴 Antumi 的端到端设备握手及 Orca/T3 的配对产品流程，但不应本轮顺手实现密码学、账户体系与公网中转。
5. **Quick Tunnel 不作为生产方案。** 最新官方文档已支持邮箱 OTP，不能再说“完全没有认证”；但仍无 uptime guarantee、200 in-flight 上限、不支持 SSE、每次重建 hostname 改变，邮箱认证只支持交互式浏览器。
6. **不承诺后台常连、免费无限流量、中国大陆网络质量或离线主机立即吊销。** 这些都需要真实环境验证。

## 2. 相比上一轮的新证据

### T3 Code：设备准入、路由和通知应拆开设计

证据：[Remote access](https://t3.codes/docs/remote-access)、[Mobile notifications](https://t3.codes/docs/mobile-notifications)，本轮实际读取官方正文，未运行产品。

- Host 支持 LAN、Tailscale、VPN、public URL、SSH、T3 Connect 多路由；连接路径不等于设备身份。
- LAN/private network 使用一次性 pairing link；长期 session 闲置 30 天需要重新配对。
- T3 Connect 可开启“新设备需批准”，短码有效 10 分钟，可撤销。
- 配对/会话可带权限 scope，如 orchestration、filesystem、terminal、relay 的读写权限。
- **仅有直连或 Tailscale 不提供后台推送。** 手机和 Host 均登录 T3 Connect、Host 发布 activity、手机允许通知才具备该能力。
- 最新远程文档还描述 linked environments、继续线程到另一机器及明确的数据搬运限制。这比 docs/16 的旧快照更完整，但不是本轮要实施的手机基础功能。

**借鉴**：连接状态、应用授权状态、通知状态三个独立区域；不要只显示一个“已连接”让用户以为三者都有效。

### Orca：Needs you 入口与明确的失机/吊销语义

已锁定官方源码快照：

`61d08dfec2c04f8233351f07a6aa3b5235358902`

- [Mobile companion 源文档](https://raw.githubusercontent.com/stablyai/orca/61d08dfec2c04f8233351f07a6aa3b5235358902/docs/site/content/docs/mobile.mdx)
- [Remote Orca Servers 源文档](https://raw.githubusercontent.com/stablyai/orca/61d08dfec2c04f8233351f07a6aa3b5235358902/docs/site/content/docs/remote-servers.mdx)
- [mobile-pairing-offer-scope.ts](https://raw.githubusercontent.com/stablyai/orca/61d08dfec2c04f8233351f07a6aa3b5235358902/mobile/src/pairing/mobile-pairing-offer-scope.ts)

本轮文档证实：

- Agent Home 的 **Needs you** 聚合工具审批和访问请求；手机是 Host session 的视图，不是另一套云端 Agent。
- 同一列表可呈现多个 Host 的工作区与状态，创建工作区时先选目标 Host。
- 手机保留草稿、未发送消息和评审文本；离线发送排队属于明确产品行为，不是简单 WebSocket 重试。
- 默认配对授权不是企业只读/按仓库沙箱：配对手机能读文件、输终端、控制 Agent。
- 移除手机上的 saved host **不等于** Host 侧吊销。
- Host 吊销会关闭本 Host 活动连接；relay 清理与 remote-runtime 委派授权同步需要连通性，不能保证离线 Host 的即时跨端吊销。
- 配对 offer 到期与已配对设备授权到期是两回事。
- 小段实际源码明确拒绝把 `scope === 'runtime'` 的链接当成 mobile pairing，说明客户端类别必须有协议边界，而不是 UI 文案。

**借鉴**：手机待处理入口、草稿不丢、Host/项目来源可见、逐设备吊销。**不照搬**终端、账号切换、Git merge 等高风险操作。

### Antumi：可直接参考的分层与真实限制

本地快照：

`1b4869d0ff76986b16ee40c89d2fd1d0778d7a42`

本轮读取：

- `../antumi-reference/docs/MOBILE.md`
- `../antumi-reference/packages/protocol/src/mobile-access.ts:4-8,116-119`
- `../antumi-reference/packages/core/src/rpc-server.ts:123-124,171-174`
- `../antumi-reference/packages/core/src/mobile-service.ts:306-365`

源码证实：

- 每个手机请求在 handler 前检查 `mobileMayCall`；方法不在名单默认拒绝，通知也过滤。
- 设备有 `view` / `operate`；权限变化立即更新现有连接，撤销删除授权并关闭该设备所有连接。
- 配对生成随机 32 字节 PSK；确认结果绑定手机公钥，设备 ID 从公钥导出。
- 文档将 core 授权裁决、gateway 网络/加密、relay 密文转发分开。
- 文档明确提醒：**能发消息的 operate 手机仍能通过 Agent 做其权限范围内的文件和命令操作**；“手机没有终端按钮”不是安全沙箱。
- 手机信息架构为会话/任务/智能体/我的；“等你、工作中、最近”分节，待验收卡片提供明确接受/打回。
- 失联手机能看已缓存内容，不能把旧审批卡当作仍有效；非幂等操作结果不明不自动重发。
- 项目原计划公共中转未做，改用用户自有 bridge/WireGuard。不能把它写成已有公共云服务。

**验证口径**：上述是本轮源码阅读。`docs/MOBILE.md:507-526` 记载原项目的 Noise 向量、进程内端到端及 Android 模拟器验证，也明确列出相机、真实 LAN/Tailscale、后台行为、不同 Agent 多设备审批未充分验证；**不是本轮复跑结果**。

## 3. 响应式 Web / PWA / 原生的选择

| 方案 | 当下收益 | 约束 | 决策 |
|---|---|---|---|
| 响应式 Web | 复用 Rust RPC、状态机、页面；无需商店或新运行时 | 浏览器后台会暂停；页面可访问不代表安全远程 | 本轮做 |
| PWA | 主屏图标、独立窗口、统一入口；以后可接 Web Push | manifest、HTTPS/localhost、浏览器差异；不是永久后台进程 | 下一阶段 |
| 原生 | 安全存储、生物识别、系统导航、平台通知整合更直接 | 签名/发行/升级、相机和后台权限、平台维护成本 | 有明确需求和真机验收后再做 |

官方依据：

- [MDN：Making PWAs installable](https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps/Guides/Making_PWAs_installable)：安装要求 manifest；Chromium 所需 name/icons/start_url/display；HTTPS 或 localhost/loopback。普通 LAN HTTP 可浏览，不等于满足 PWA 安装条件。
- [WebKit：Web Push for Web Apps on iOS and iPadOS](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/)：iOS/iPadOS 16.4 起 Home Screen Web App 支持 Web Push，需要用户交互触发授权，涉及 Push API、Notification API、Service Worker。**不能把添加主屏幕等同于推送已接通。**

PWA 首版可仅缓存版本化静态壳；不默认离线缓存会话正文、provider 数据、`/session` 或 RPC。Service Worker 不是可安装的唯一前提，也不是必须先做的一大套离线数据库。

## 4. 三条远程路径比较

| 路径 | 网络层 | 应用仍需承担 | 风险/取舍 |
|---|---|---|---|
| 直连 LAN / 已有 overlay VPN | 已有可达路径、私网 ACL | 设备授权、项目范围、请求权限、吊销 | 最少新增服务；VPN成员身份不等于应用设备权限 |
| Managed Tunnel + Access | Host 主动出站；HTTPS/WSS；Access身份策略 | Access JWT验证或受信入口、独立设备scope、请求权限、活动连接吊销 | 无需开发relay；Cloudflare作为HTTP终止/处理方，不是应用E2EE |
| Workers + DO 自定义加密relay | Host和手机主动连relay，DO按Host/房间协调 | 握手、公钥固定、短期票据、隔离、重放/背压、断线恢复、运维计费 | 最复杂；只有确需relay不见正文时才值得 |

**Worker 的普通 `fetch` 不是穿透任意 NAS 私网的方案。** 要到私有源站仍需 Tunnel/Workers VPC 等受支持连接层，或者由 Host 主动建立出站连接；不能把私网地址放进 Worker URL 就宣称解决 NAT。

### Access 身份与应用设备授权的边界

- Access 解决“谁可以经过边缘入口到这个应用”；应用解决“这台设备能看哪个项目、能否发送或批准、何时撤销”。
- 不信任裸 `Cf-Access-Jwt-Assertion` 头或邮件字符串。源站验证签名、固定预期 issuer、正确 audience、exp/nbf，并处理 JWKS 轮换；缺配置/取不到可用密钥时失败关闭。
- 普通浏览器 WSS 不能依靠前端随意加自定义认证头；同源 cookie/受保护导航与具体 handshake 行为需要独立验收。
- WebSocket 建立后的权限不能只靠初始 Access 检查。应用应逐请求校验当前设备状态，撤销主动断开；Access 过期/注销时的现存 socket 行为不能未经测试声称安全。
- 不把 service token、Tunnel token 或应用全局 token写入二维码、URL query、前端存储或日志。

## 5. Cloudflare 官方约束

Cloudflare 官网本轮多次 EOF，浏览器也 `ERR_CONNECTION_CLOSED`；随后通过官方 GitHub 文档仓库读取正文，锁定快照：

`bc813aea25f61510d78263bf2d84b96aa26dc553`

以下为文档能力，**没有实际部署或压测**。

### Tunnel 与 Quick Tunnel

- [Tunnel](https://raw.githubusercontent.com/cloudflare/cloudflare-docs/bc813aea25f61510d78263bf2d84b96aa26dc553/src/content/docs/tunnel/index.mdx)：`cloudflared` 主动出站，映射公开 hostname 到本地服务；不需要开放源站入站端口。
- [Tunnel integrations](https://raw.githubusercontent.com/cloudflare/cloudflare-docs/bc813aea25f61510d78263bf2d84b96aa26dc553/src/content/docs/tunnel/integrations/index.mdx)：Access 是额外的身份感知代理，不是 Tunnel 自动具备的用户授权。
- [Quick Tunnels](https://raw.githubusercontent.com/cloudflare/cloudflare-docs/bc813aea25f61510d78263bf2d84b96aa26dc553/src/content/docs/tunnel/get-started/quick-tunnels/index.mdx)：
  - `--allowed-mail` 需要 `cloudflared >= 2026.9.2`，浏览器邮箱 OTP，不支持非交互客户端；
  - 无 uptime guarantee、200 in-flight 请求，超额 429；
  - **不支持 SSE**；
  - hostname 每次重建变化，定位测试/开发。
- 当前 Agker 的 Web UI RPC 是 WebSocket，不应误写成“SSE因此页面一定不可用”；但上游模型流涉及 SSE，不能把整个应用/代理端口原样公开后忽略该限制。

### WebSockets

[官方 WebSocket 文档源](https://raw.githubusercontent.com/cloudflare/cloudflare-docs/bc813aea25f61510d78263bf2d84b96aa26dc553/src/content/docs/network/websockets.mdx)：

- 支持代理 WebSocket；
- WAF 检查初始 upgrade，建立后不再逐帧检查；
- 网络更新/空闲超时可断连接；
- 必须实现 heartbeat、重连、权威状态恢复和幂等，不能依赖“永不掉线”。

### Workers / Durable Objects

- [Workers limits](https://raw.githubusercontent.com/cloudflare/cloudflare-docs/bc813aea25f61510d78263bf2d84b96aa26dc553/src/content/docs/workers/platform/limits.mdx)：当前快照 Free 100,000请求/日、10ms CPU，128MB/isolate；HTTP没有固定 wall-time上限不代表连接可靠或CPU无限。安全关键 Worker quota失败应 fail-closed。
- [DO limits](https://raw.githubusercontent.com/cloudflare/cloudflare-docs/bc813aea25f61510d78263bf2d84b96aa26dc553/src/content/docs/durable-objects/platform/limits.mdx)：收到的 WebSocket message 上限32MiB；不能拿它当应用允许的大帧尺寸。
- [DO WebSockets/Hibernation](https://raw.githubusercontent.com/cloudflare/cloudflare-docs/bc813aea25f61510d78263bf2d84b96aa26dc553/src/content/docs/durable-objects/best-practices/websockets.mdx)：
  - hibernation保留连接，但内存状态会重置、constructor重跑；
  - per-socket attachment 上限16,384字节，连接关闭后消失；
  - 仅DO作为WS server支持休眠；outgoing WS不休眠，timers等也影响休眠。
- 因而自定义relay应让Host和手机都主动接入DO的server端连接；按Host分片保存最小路由元数据，不把全部授权仅放内存。
- 数据帧应采用远低于平台上限的应用限制、限速和背压。计费涉及请求/消息、活跃时长和存储，**未核价格，不宣称免费**。

[Access JWT验证官方源](https://raw.githubusercontent.com/cloudflare/cloudflare-docs/bc813aea25f61510d78263bf2d84b96aa26dc553/src/content/docs/cloudflare-one/access-controls/applications/http-apps/authorization-cookie/validating-json.mdx)明确要求验证issuer/audience/时效，不是只验签名即可。

## 6. 当前本地实现与本轮可落地改进

源码依据：

- `.//crates/agker-web/src/main.rs:158-212`
- `.//dist/style.css:88,341-367`
- `.//dist/index.html:5`
- `.//dist/app.js:419-468`

现状：

- 已有 `100dvh`、多个宽度断点、手机侧栏与上下文抽屉，不是完全没做响应式。
- 小于540px仍保留64px rail；应评估手机内容宽度与主操作可达性，而非重新堆断点。
- viewport 当前没有 `viewport-fit=cover`；本轮所读CSS没有safe-area保护。
- WebSocket有退避重连、重连后取 `/session` 和会话恢复；这不是设备配对或完整手机后台恢复协议。
- `/session`返回全局 token，same-origin注释明确写着非浏览器无Origin可取得，不能拿它当公网认证。

### M0：本地手机UI，本轮建议实施

1. **安全区与键盘**：加safe-area顶部/底部边距；输入框、底部操作和任务抽屉不被遮挡；保留缩放，不禁用系统文字放大。
2. **窄屏单主任务**：聊天、任务详情占满主区域；项目/会话上下文通过明确按钮打开；抽屉关闭恢复触发按钮，不能让隐藏区域可聚焦。
3. **操作尺寸与横向内容**：主要触控目标目标值44px；长路径/模型名可换行或省略且可查看完整值；代码块单独横滚，页面本身不横滚。
4. **状态可恢复**：断线明确展示“离线/重连/需重新认证”；保留当前草稿，旧响应不覆盖新会话。不要自动重放批准、删除或执行。
5. **待处理优先**：从现有真实任务状态生成“待批准/待验收”入口及计数；显示项目/执行者和到具体任务的链接。**没有真实工具审批协议时不伪造工具批准按钮。**
6. **设备级偏好**：手机密度/字号/跟随系统等本地偏好不强行覆盖桌面；与主线外观schema保持同一校验规则。

### M1：设备准入和只读远程地基

先做本地可测协议，不部署：

- 独立mobile gateway或明确的remote listener，默认关闭；不能复用公开 `/session` 发全局token。
- 短期、一次性、高熵配对票据；Host确认设备与权限；票据过期/重用/重启失效有明确规则。
- 每设备独立身份及`read`/`operate`授权，后端默认拒绝未知方法、过滤通知并检查资源归属。
- 吊销关闭活动连接；降低权限逐请求生效；客户端取消保存不冒充吊销。
- 操作审批绑定request/run/project/device/版本与过期时间；首个有效决定落事务，后到者获得gone/conflict。
- 普通消息发送用idempotency key；审批/删除结果不明先查询，不盲重发。
- 本地浏览器可使用服务器维护的设备session、安全cookie等成熟机制；若计划E2EE，应另立已审查协议，不能自创加密算法。

### M2：经批准后再做 Tunnel + Access 验收

前置 M1通过、用户另行同意账号/域名/流量处理，才创建资源。静态页面、API和WS覆盖同一认证政策；代理原始模型端口、诊断、安装接口不顺便公开。验证Host/Origin反代行为，但不能为“能连通”直接关闭Origin检查。

### M3：确需内容不经relay明文时再做加密中转

认证Host与设备、配对固定Host公钥、每连接新密钥、AEAD防篡改与序号防重放；relay只看匿名路由/密文，仍能看到IP/时间/流量。增加租户隔离、限流、背压、失联过期和强制撤销。

**浏览器E2EE额外边界**：如果承载前端JavaScript的服务器被攻破，恶意JS可在加密前读取明文；不能把“relay不拿密钥”夸大成任意Web供应链攻击下仍保密。原生客户端也需签名与更新信任链，不是自动安全。

## 7. 验收清单与限制

本轮没有运行下列测试，均为实现后的验收要求。

### 本轮本地门禁

- Chromium视口320/360/390/430px、平板、横屏；聊天/任务/模型/设置无页面横向溢出。
- 200%文字、触控目标、reduced-motion、深浅主题；抽屉/任务dialog焦点和返回行为。
- 草稿→切页→断网→重连不丢且不串会话；请求返回晚于切换不覆盖新界面。
- 断线时审批/执行不可被悄悄排队；重连读取权威状态，已处理请求不能再次执行。
- 既有源码及包内Chromium门禁继续全跑，不以截图或CSS静态检查代替。
- 真机Safari/Android键盘、safe-area、返回前台和Wi-Fi/蜂窝切换另列未验；桌面模拟视口不能代替。

### 设备与远程上线闸门

- 未认证、不带Origin、伪造Origin/Host、伪造Access头均不能取得应用全局凭据。
- 配对过期/重放/并发使用；未知设备、错误Host身份、只读写请求、未知RPC默认拒绝。
- 设备A不能读取设备B未授权项目；新增RPC不自动开放给手机。
- 降权立即生效，吊销断开所有本机活动连接，重启仍拒绝；离线Host标记“待确认”而非“已全局撤销”。
- 两设备同时审批只执行一次；重复消息不重复启动；未知结果不盲重试。
- Access JWT错误issuer/aud、过期、JWKS轮换与网络失败均有失败关闭测试。
- Access登录过期/注销、WS断线、Host重启、DO休眠重建/强制更新、429/配额耗尽/慢客户端均正确恢复或明确报错。
- 日志/二维码/URL/通知不泄露全局token、provider key、配对秘密或待批准完整敏感命令。
- PWA仅HTTPS时宣称可安装；推送需单独订阅和失效清理，不以VPN连通冒充推送可用。

**最终边界**：本研究只完成文档与源码核实。CF中国大陆连通性、真实移动设备、真实推送、实际Cloudflare身份策略、费用与合规、真实模型执行均未验收；没有部署任何公网服务。
