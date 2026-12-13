> 公开源码说明：本文为分阶段历史记录，部署主机地址、上传目录及开发机路径已泛化；部分旧方案已被后续实现取代。当前开发入口见 [开发交接](../DEVELOPMENT.md)。

# 34 · 三竞品第二轮整改与0.1.11-1验收

日期：2026-12-13（执行主机Asia/Shanghai）。这是局部候选验收，不是全产品对齐、真实供应商或NAS升级完成报告。

## 1. 重新读取的三份源码

| 参照 | 固定提交 | 研究 |
|---|---|---|
| zcc050/orca | `402c22c7463caa02686e80388ef93273cf6d4fd4` | [25](25-orca-source-refresh.md) |
| zcc050/t3code | `1b9162fb3b74d9b80a16d4107f7a3ea908f00e94` | [26](26-t3code-source-refresh.md) |
| flyhero/antumi upstream | `5f88e6df5caa19505244e0f3c6c93e9cb68d0fe2` | [27](27-antumi-source-refresh.md) |

Antumi用户fork仍固定`1b4869d`且保留原本57条改动/未跟踪项，原版以独立worktree阅读，不merge覆盖。fork有Web，而原版没有该packages/web；历史docs07已更正来源。三项目实体/协议不完全相同，不按名字计完成率。

十路分工为三份研究、分区样式、新Agent驱动、任务关系后端、任务导航前端、三名独立审查；完成的代理复用于整链验证与旧测试修整。

## 2. 已落地整改

- **空间分界**：保留五套配色与现有结构，补明确区域/行线和表面语义；去掉运行时对`light-dark()`的依赖，明确light/dark/system、高对比与forced-colors。用户原截图的精确根因未在原设备复现，不能断言旧WebView就是原因。
- **任务主线**：默认按任务ID分组，普通对话仍在未关联集合。任务讨论与执行attempt分开；详情保留历次执行、同cid不同run、归档和missing历史。关系只来自服务端attachment审计/原子讨论记录，不从标题、项目或最后指针猜。
- **数据保护**：讨论关系FK、执行历史trigger阻止任务级删除抹掉证据；跨任务/协作绑定拒绝；归档保留关系；讨论不提交/批准/启动任务。
- **更多对话驱动**：从三种扩展到五种已实现适配器，新增OpenCode/Node Kimi受限ACP，精确session、模型确认、协议失败关闭、自然非零退出保护。安装和认证就绪不是同一状态；这不等于五种全部账号实测可用。
- **集成终态**：web消费层同时要求逻辑正向终态，拒绝仅exit0、未知frame或错误Result冒充成功。既有Gemini plain保留单独兼容门。
- **移动缩放**：visualViewport缩放不误当软键盘压缩；模拟事件覆盖，不冒充真手机验收。

详见docs28—33。权限UI/ACP客户端fs和terminal、私有scope登录/readiness、新驱动第三方路由、独立daemon接管仍未完成。

## 3. 故障和修复经过

1. 独立分区审查发现1100×650多行任务板轨道被压缩、卡片进入下一行标题，作者修为内容驱动行高，复验通过。
2. Agent独立审查发现晚到stdout和未知Codex envelope误解释；修复并新增独立契约测试，自然exit7竞争重复8次。
3. 第一轮verify退出1是新增runtime测试格式未统一。主线只格式化该测试，清除agents已不再引用的agentd依赖，由Cargo offline刷新lock。最终fmt/clippy/test退出0，最终日志无warning。
4. 首轮浏览器15门中仅旧`ui-real-gateway`失败：它假定搜索后组头必须写“搜索结果”，与任务分组新合同不符。独立代理仅改测试，先负查询零结果、再正文FTS snippet、准确cid与unlinked归属，比原断言更强。没有为通过测试改生产搜索语义。
5. 包审计首次误用系统旧Python，其tar.extractall不支持filter参数；改用已有当前Python，不安装依赖、不弱化tar安全过滤。重跑通过。
6. NAS第一次上传HTTP502，查远端无候选后一次重试成功。第一次dry-run缺wizard参数被拒；读实际向导后明确保留4790再预检成功。

## 4. 最终可验证结果

### Rust及静态门禁

`PATH=<private Node>:$PATH bash scripts/verify.sh`：退出0。

- agentd 17、agents lib43 + 独立integration12、proxy25 + HTTP24 + wire2、store104、web26，共 **253项Rust测试**，0失败。
- `cargo fmt --check`、workspace/all-targets strict Clippy offline/locked、JS语法、package checker正负例、shell语法全部退出0。
- 最终verify日志无warning。之前独立clippy曾有unused dependency提示，其历史事实保留在docs33，不将旧结果改写。

### Chromium完整源/包门禁

`scripts/test-browser.sh`的15个门在**源dist/debug binary**和**FPK解包release binary/已stamp dist**均完整退出0：

panel-resize、ui-workbench、appearance-ui、mobile-ui、ui-region-boundaries、ui-region-review、task-conversation-ui、collaboration-ui、model-manager-ui、ui-accessibility、ui-real-gateway、task-conversation-real-gateway、collaboration-real-gateway、model-routing-e2e、restart-recovery。

其中分区1159断言、独立UI83场景、任务真实网关35组、通用真实网关10组（含既有完整task-ui-workflow）、协作真实网关和强制重启全部通过；这些数有不同维度与重叠，不求和当功能总数。真实gateway使用throwaway SQLite和确定性CLI fixture，无真实供应商请求。超过500事件历史分页、FTS、审批/重做/验收和实际进程重启都有整链覆盖。

最终源截图目录：`/tmp/agker-browser-gates-7w0WV6`；最终包截图：`/tmp/agker-browser-gates-v58VX2`。主线实际打开聊天1440分区及真实任务分组截图复查；其余代表截图由UI实施者/独立审查者打开验证。不是只检查CSS token。

## 5. 成品与可追溯性

- 本地：`./deliver/agker-0.1.11-1-x86.fpk`
- 大小：**5,408,096 bytes**。
- SHA256：`1f94b8f1a5c8c9f6a756f94a5de88946fbc86af5a5178aa06a4c1e882266db99`。
- 未签名，不捆绑Node，非公开发行签名包。
- build asset stamp：`0.1.11-1-29fafd5bcf501e88`。
- release binary SHA256：`9af959a385b2dfa4cd4ccf379ef3b7d8d1dda49062e132be9f64c51b1c271c8e`。
- package checker：31文件通过。主线重新复制source dist到独立临时目录、用同一release binary重做stamp，与包内25份生成文件逐字节相同。不是错误要求带stamp文件与未stamp源字节相同。
- 未git commit/push。未改系统网络/代理/权限配置。

## 6. 云NAS结果与阻塞

已授权profile只读确认当前NAS **running / 0.1.10-2 / 4790**，取代旧文档0.1.9-5记录。本轮候选成功上传到：

`<NAS_PRIVATE_UPLOAD_DIR>/agker-0.1.11-1-x86.fpk`

应用中心预检明确volume1、launcher_port4790，返回：

- `dry_run=true`，`canUpgrade=true`，`isSystemVersionMatch=true`。
- 目标0.1.11-1；installedInfo仍0.1.10-2。
- `status=unsigned`、`reason=signature_missing`、`requiresConfirmation=true`。
- `install_task_id=null`、`install_start_response=null`，**没有开始安装**。

须通过正常应用中心界面确认未签名包并保数据升级；没有绕过签名、修改信任、卸载或install-local。NAS运行仍为旧版，不能称新功能已部署，也不能称真实账号、真手机或NAS保数据迁移已验收。升级任务21继续保留。

## 7. 仍未完成的产品差距

本轮解决的是三项投诉对应的局部实现和验收，不是整体“已可用”的无限声明。下一优先是Agent私有scope认证/readiness和工具审批闭环，再做真实模型连续两轮、NAS保数据升级及手机实际浏览器验收；profile、工作树写操作、独立daemon接管、成熟手机授权、调度/插件等仍按总基线继续推进。CF没有开放公网入口。
