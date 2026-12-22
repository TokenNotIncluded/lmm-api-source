# 新架构进度

## 当前状态

### 模型能力同步（2026-12-22）

自动管理的 OpenRouter 模型按报价批次重新核对输入类型、推理和工具调用，价格相同也可刷新。models.dev 只作公开交叉核对。Chat 和 Gemini 视频回归已纳入 relay-regressions，生产版本及实际供应商推理需另行验收。

### 跨平台协议矩阵及字段诊断（2026-12-21，台北时间）

本轮实现绑定 [`cba678f3`](https://github.com/TokenNotIncluded/lmm-api-source/commit/cba678f337bd21ea668b542aa8a775d1d0462f00)，已推送，未发布或部署。三平台矩阵区分正常结束、截断、部分响应和 HTTP 正文提前断开，检查必需用量及已知可选字段的合法性、总量和缓存分区的一致性；可选负向测试覆盖必填字段、错误字段类型及互斥限额，可选视觉测试对四种协议生成并传入随机纯色 PNG。报告只保留固定诊断标签，未知供应商字段及错误代码脱敏。历史测试先复现截断与矛盾用量误判，再通过回归。

Core 400/422 诊断新增固定类别、已知字段根及证据来源，不保留供应商原始错误正文。诊断与纯错误包审核、回退、计费及结算决策保持独立。[Linux Core 回归](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/50677330605) 25 + 7 + 56 项通过；[最终三平台矩阵](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/50678018773) Windows、Linux、macOS 各 17 项通过；[主线快速检查](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/50678018871) 通过。Windows Core 原生服务端仍待 Unix 平台边界适配，不能将 CLI 或 Python runner 的通过当作服务端通过。

真实付费模型测试仍缺专用限额 Secret `LMM_MATRIX_API_KEY`，未运行，独立业务验收也未执行。生产未切换，不能声称已有历史错误的具体字段已复现或上游已经恢复。详见 [矩阵说明](../tests/live_protocol_matrix/README.md)。


### 终帧空审计字段与 HTTP 错误处理修复（2026-12-09，台北时间）

本轮继续修复已确认的代码缺陷并完成双节点部署。实现绑定 [`9a0f7e12`](https://github.com/TokenNotIncluded/lmm-api-source/commit/9a0f7e129822758027735492675fa7558821fa86)，仅在上一轮已安装 Core 上追加本轮改动，线上源码身份为 `6de095aa467c1dd69da5ce5db0f0539f0cac900c`。副节点于 20:31:00、主节点于 20:31:32 完成切换；20:32:41 回读确认运行二进制摘要一致，live、ready、model-ready 通过，主站 HTTPS 返回 200，自动重启数为零。完整 schema manifest 与配置摘要均不变。

Responses 内容转换现在接受既有 `attribution`／`linapi_cache_billing` 补充字段为 null，继续拒绝错误类型及未知字段；权威用量和费用仍取自原回执。在任何相关投影前校验原始 JSON，避免重复 ID 或用量键因重序列化而折叠。HTTP 400–599 的诊断读取使用整个正文的短预算，读取超时、截断或超量保留已收到的上游状态；请求取消和整体截止时间继续传播。只有已审核状态与完整纯错误包才能确认未受理，诊断缺失不会授权重放或释放未知用量预留。

[云端验证](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/48295678905)先反向应用修复提交，确认 nullable 终帧与已审核 503 卡住正文的两个反例失败，再恢复相同补丁通过本次 8 项新增回归及既有安全切换正例。真实 TCP 覆盖完整响应、断开、慢速分块、取消及总超时；隔离 PostgreSQL 核对待核对状态、可用余额、预留余额和备用调用数。前轮兼容与资金边界门禁、正式编译及制品校验也通过。

历史渠道 #48 的具体字段仍未保存，本次反例证明代码缺陷，未声称还原了每条历史请求。供应商 HTTP 400／429／502 的实际条件仍需其返回证据；本轮未发起付费推理、修改已发布路由或直接连接生产数据库。未审核错误新增读取最多一个短诊断预算；健康检查不包含上游可用性。两节点在验证既有恢复制品及无运行引用后，清理本轮旧槽和临时安装包共 178,976,632 字节，没有新建备份。源码身份、红绿结果、账本断言及部署回执见[完整记录](reports/stream-followup-2026-12-09.json)。

### 流解析兼容修复与双节点部署（2026-12-09，台北时间）

本轮修复已推送并部署。实现绑定 [`d3bc3218`](https://github.com/TokenNotIncluded/lmm-api-source/commit/d3bc321893ff81b1e1f3898506f4607a48ecb97f)，在原已安装源码上仅叠加审核过的 Core 改动，线上源码身份为 `2c3be46bd3751bc3eab7101f7a3bc2c823cb23c0`。副节点于 19:30:37、主节点于 19:31:04 完成切换；19:32:41 回读确认两个运行进程的二进制摘要均为 `7133ed513772f8dff3aea7f89d4486db5c457c6e2250775f4fe965f4ea3ed259`，live、ready、model-ready 均通过，主站 HTTPS 返回 200，自动重启数为零。新旧完整 schema manifest 相同，配置摘要不变。

Core 现在兼容 Anthropic 开始帧与终帧中明确文档化的空元数据，仅在规定层级移除允许的 null／空数组后交给转换器；非空、未知字段、错误类型和错误层级继续拒绝。合法类型的流错误经过原始帧校验后进入上游失败处理，部分输出与已观察到的用量保留，不将失败改成成功、零用量或可自动重放。SSE 解码诊断增加固定原因类别，不写入供应商正文，也不修改持久收据格式。

[云端验收](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/48287945218)中，本次 5 个 Anthropic 单元、2 个诊断单元、2 个新真实 TCP 用例及既有中断 TCP／PostgreSQL 不重放用例共 11 项定向测试通过；既有发布门禁、正式编译、源码身份与制品校验也通过。较早运行中的旧实现对照确实触发两项正例失败；重复键负例曾因有界解析器先返回 Limit 而非 Protocol 导致断言失败，修正断言后仍明确拒绝该输入。中途候选在测试通过后因补齐官方 nullable 与终帧字段而取消，未部署。

生产日志记录渠道 #49 的 24 次首帧 Unsupported，但旧日志没有保留具体字段，不能断言每次失败都由同一字段造成；渠道 #48 的终帧失败实际原因仍待新诊断确认。渠道 #47 同时存在供应商 HTTP 400／429／502，网关兼容修复不证明供应商恢复。切换后的短窗口未见新模型失败日志，未发起付费生成或直接访问生产数据库；健康检查不包含上游健康验证，历史未知用量仍等待权威回执。两节点均在校验现有恢复制品仍可用、确认没有运行引用后，删除本轮被替换的旧 Core 槽与临时安装包，共清理 178,939,210 字节，未新建备份。完整证据及验证边界见[部署记录](reports/stream-repair-2026-12-09.json)。

### 前端视觉精简与移动端修正（2026-12-09，台北时间）

本轮已推送并部署。实现绑定 [`88c34e4c`](https://github.com/TokenNotIncluded/lmm-api-source/commit/88c34e4ce479b5a7e67f135d951e4eebbe1ad9b9)，在已安装版本上仅叠加本轮 Web 改动，线上源码身份为 `31d8b6a2f8afc34c4a460b55fafe9cd8d251db99`。主站与备用 Web 均于 01:50 完成切换，每节点 542 个文件的 manifest 校验及 9 项页面／新旧入口资源回读通过。

首页移除五段说明与重复功能清单，标题改为短淡入并收紧手机间距；概览页突出钱包余额和实际操作，减少重复身份、指标解释与装饰；价格页合并计价说明、缩短搜索提示，GitHub 按钮在 320px 保持一行。价格单位、余额来源、未知与错误状态、表单错误关联及必要配置说明继续保留。七种语言的精简文案已同步，无缺失或多余翻译键。

[云端验收](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/48120493874)通过类型检查、全球版与 SSMCP 版构建、320 次定向测试执行、34 个首页场景、20 个共享控件视图、16 个控制台页面状态及 4 个有模型的价格目录状态。首屏 gzip 为 530,162 字节，低于 786,432 字节预算。正常概览和有模型目录使用隔离模拟账户，报价与单位已在截图中核对；最终控制台截图实际均为深色，不将文件名作为最终浅色复核的证据。线上浏览器已确认新首页、短 GitHub 文案、章节导航及暂停／恢复，未观察到站点脚本错误。

Core／Extensions 进程与 Nginx 配置在切换前后相同，上一版 Web 槽保留。本轮临时发布 ZIP 与 tar 包共清理 49,461,974 字节；完整源码身份、首次 fixture 失败、修复、验收范围与部署回执见[验收记录](reports/quiet-frontend-2026-12-09.json)。

### 上游 429 诊断与兼容补丁部署（2026-12-08，台北时间）

本轮修复已推送并部署。主线修复绑定 [`285c5718`](https://github.com/TokenNotIncluded/lmm-api-source/commit/285c5718074ea7df8cdc37b3f7d41476f12e0d12)，在已安装源码上仅叠加审核过的 Core 改动；线上版本为 `9bf36ecb68fb07c797b2b26d75a8a81e12d0842d`。备用共享 Core 和主节点 Core 于 11:25 依次完成切换，11:27 的运行进程摘要与同一制品一致，live、ready、model-ready 均通过，公开首页返回 200，未发生自动重启。两节点的新旧 schema manifest 完全相同，配置摘要不变，旧版本保留；本次临时安装归档共清理 49,968,016 字节。

Core 现在有界读取 429 的错误详情，只输出固定诊断类别；详情超时、连接截断或超长时仍保留已收到的 429。已知非 200 响应在读取详情前停止待发送的 Anthropic keepalive，严格接受文档化的错误详情字段，并保留非 429 原有读取行为。[云端构建](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47975616874)中的解析器、真实 TCP、429／Retry-After 和 PostgreSQL 资金边界等 11 项直接相关用例均有具名通过记录，发布编译、打包校验与上传成功。未审核错误仍不能作为未受理、零用量或自动重放的证明。

渠道 #47 的供应商返回 `429 / rate_limit_error`，错误说明为 `Upstream rate limit exceeded, please retry later`，没有 `Retry-After`；11:28 的非生成探测仍复现该响应。供应商没有说明具体限制条件，网关部署不代表其服务已经恢复。当前浏览器没有管理员登录状态，已发布路由未修改；仍需供应商恢复或可用且已授权的备用渠道。没有直接连接生产数据库、执行迁移或发起有效的付费推理请求，历史未知用量继续等待权威回执。来源身份、测试、部署与暂存校验修正见[本次事故记录](reports/upstream-rejection-2026-12-08.json)。

### GitStore 独立商店（2026-12-08，台北时间）

历史商品、库存、订单与收据保留。独立 [GitStore v0.1.0](https://github.com/LIghtJUNction/gitstore/releases/tag/v0.1.0) 已发布 Linux/macOS 的 amd64、arm64 包与校验文件，LMM 固定依赖该版本。当前实现包含每用户稳定的托管 age 身份、资料页公钥复制、文本／文件／唯一库存组合、一次性兑换券、自动交付、库存查询与补货，以及站内余额和卖家自有 EPay 收款。

Core94 将普通余额与销售收入分别记账。新销售净收入进入 `sales_credit`，只能用于获授权的消费，不能用于站内转账或原充值退款；预留、释放、完整及分次退款均保留原资金来源。普通余额继续按原规则使用。共享买家、卖家与平台账户、外部退款形成的普通债务及历史 Commerce 分次退款也纳入检查。迁移保留既有普通余额及不可变记录，不追溯推断已混合或已花费的历史资金。

最终功能验收绑定源码 [`1f7cf6c9`](https://github.com/TokenNotIncluded/lmm-api-source/commit/1f7cf6c95a1849ef2b4c7638829a2a5aa5ee3824) 与[云端运行 47969485608](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47969485608)。Core 商店、资金、升级与余额投影 115 项通过，其中包括新增 13 项销售来源 PostgreSQL 测试；真实浏览器综合流程 1 项、age 7 项、Web 29 项与类型检查、Go 7 个包的竞态测试、分发 61 项全部通过。浏览器实际访问资料页，点击复制后从原生剪贴板读回完整公钥，并核对当前用户、只读输入，以及接口和页面不含 age 私钥。商家页优先显示商品和库存，发布表单收起再展开保留草稿；页签保持单行及正文间距，手机公钥完整换行显示。12 张桌面／手机截图另行逐张复核，购买、交付、补货与公钥复制没有阻断问题；共享固定导航与浮钮的局部覆盖、手机成功提示和横滚标签的可视范围均在验收记录中保留。

账本收据的 9 条原始分录另行重算。测试中的 200 credits 余额订单产生卖家销售收入 190、平台普通手续费 10；随后卖家自有收款订单只支付销售余额手续费 10，外部本金不进入站内钱包。最终普通余额为买家 800、卖家 0、平台 10，销售余额为 0、180、10；两种预留均归零，4 本 journal 各自合计为零。重复兑换和重复库存返回 409，重复回调及文件领取保留原交付。

五种 Core94 catalog 已在隔离 PostgreSQL 中实测；前 93 个组件及原有 136 份 schema SQL 保持原字节。Core92 经 `core-git-store-v1` 升至固定 Core93，再经 `core-git-store-sales-credit-v1` 升至 Core94；当前启动不会代做迁移。本轮没有执行生产数据库迁移或部署，也没有发起真实渠道付款。供应商路径使用隔离签名 fixture，生产启用仍按既有切流合同执行。具体版本、结构指纹、原始收据、失败修复与验收边界见[完整验收记录](https://github.com/TokenNotIncluded/lmm-api-source/blob/51325aec60f5824ffc05dd3b60949e8283383852/docs/reports/gitstore-acceptance-2026-12-08.json)、[使用指南](gitstore.md)及[资金与升级合同](core-git-store.md)。

### Core 初始化、历史账务与退役回归修复（2026-12-08，台北时间）

本轮修复已推送至主线，完整验证绑定源码 [`3f6c3294`](https://github.com/TokenNotIncluded/lmm-api-source/commit/3f6c3294b348f9f42e0d8948098ff0c856be7cf9)。首位 owner 初始化现在识别 Core92 新增的亲和写入种子行，并继续拒绝缺失、被修改或已有业务数据的数据库。注册回归改用隔离数据库，验证重新加载后的持久注册策略优先于启动默认值；注册与邮件开关、实际邮件验证能力仍是创建账户的必要条件。

Core92 的可选中继组件已补齐当前 billing、billing + profile、billing + Store、billing + profile + Store 四种安装组合受认可的完整结构指纹。摘要来自固定源码在隔离 PostgreSQL 18.6 中执行正式目录查询的结果；组件清单、原始收据和已升级 Store 的严格匹配规则保持有效。四种组合均在可选 SQL 安装后检查 readiness。profile 回归另行验证未知列被拒绝、Core／OAuth 收据不变及移除该列后恢复；纯 billing 回归也保留未知列拒绝断言。

删除已无生产调用方的邀请激活、周决策执行及其专用解析代码；保留仍被密钥创建使用的 `credential_id`，绘图专用辅助函数仅在测试中编译。退役入口测试使用当前生产路由工厂组合，覆盖 7 条退役兑换／订阅重置路径与 4 种身份的 28 个请求，并逐次核对余额及相关订阅、计费、审计快照未变化；这项组合测试不等同于完整主程序 HTTP 验收。历史订阅和返佣测试以隔离数据库中的历史预留请求及已接受付款证明夹具重建历史状态，后续结算、退款和重放调用实际业务实现。

真实 Core 主进程另行验证：保留内部配置工厂的 8 个用例；公开进程在没有 `core_assistant.agent_turns` 插入权限时可以就绪，认证后的 UDS 返回 `identity.read` 和 `teams.read`，不含 `assistant.*`。撤销 `core_identity.users` 的 SELECT，并确认表级及列级读取权限均不存在后，权限检查和进程启动均必须以 `MissingPrivileges` 拒绝；合成上游调用数始终为零，stderr 不得包含所检查的数据库 URL 与四项凭据值。

| 验证范围 | 实际结果 |
| --- | --- |
| [主线快速检查](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47891549547) | success。 |
| [完整 Core 组合验证](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47891549402) | 整体为 `success`。8 个 Rust 分片、全目标 Clippy、Go 合同与竞态检查、PostgreSQL、原生 protobuf 容器与审核基线的财务导入全部通过。 |
| [Core 协议与恢复](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47891549402/job/146883099337) | 主库 1283 项通过、15 项原有忽略；重复事件 acknowledgement 回归另执行 10 次并通过。Go 合同与竞态、Store/support PostgreSQL、跨语言 fixture 事件进程恢复及服务边界检查通过。 |
| 初始化与身份 | schema／身份 341 项通过、16 项原有忽略，两个注册策略用例和四个管理员用量用例均通过；主程序目标 18 项通过（含首位 owner 的 6 项边界检查），首位 owner 集成 7/7 通过。 |
| 请求错误与用量回执 | 模型分片 432 项通过、1 项原有子进程入口忽略；Responses 分片 105 项通过、4 项原有子进程入口忽略。429／Retry-After、未知回执保留预留金额与重启后不重复派发用例通过。 |
| 历史资金与中继 | 拼装账务 21/21、中继 commerce 32/32、OAuth 17/17 通过；历史推荐回归 9 项通过、1 项原有忽略。四种安装组合的 readiness、实际字节计费、退款与重放均通过；订阅 13/13 通过，含 28 个退役入口请求及历史争用、重放和退款尾段。 |
| [合成支付进程](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47891549402/job/146883099526) | integration-1 负责的独立支付进程验收输出 `PASS`；其他分片按分工跳过该步骤。 |
| [实际进程与退役边界](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47891549402/job/146883100076) | integration-4 的 40 个目标共 202 项通过、14 项原有忽略。8 个内部配置用例、两次实际 main 正向启动与身份权限撤销后的拒绝均有具名通过记录。 |

早期验证的失败记录保留：[首次编译](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47870549121)、[退役回归对齐](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47873214418)、[可选结构与实际进程](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47882352278)。最终版本保留资金断言与精确结构匹配，本轮没有新增 `ignore`；最终执行结果以上表固定版本为准。可选浏览器任务按默认配置跳过，本轮没有 Web 修改。

本次新增的只读日志窗口为台北时间 02:32–02:55，主节点检查 13 条记录、备用节点 0 条；未达到 2,000 条截断上限，未发现新的模型失败、结算失败或其他 ERROR／WARN／panic 标记。本轮只提交源码和开发验证，没有部署 Core、连接生产数据库或发起实付与真实付费模型调用；原持续日志排错目标保持 `active`，历史未知用量继续等待权威回执。

### 请求诊断修复与退役入口清理（2026-12-07，台北时间）

修复 [`6effeee0`](https://github.com/TokenNotIncluded/lmm-api-source/commit/6effeee05f341b9eae982473afc5c9035ccf277d) 已推送并部署。上游返回 429 或其他 HTTP 错误后，连接取消曾覆盖原来的错误摘要；现在桌面列表、手机列表和详情同时保留上游错误与取消原因。最终用量回执缺失、正在核对和等待回执继续分别显示，资金与结算状态沿用原始记录。

预览工作流仅在已退役的助手测试文件仍存在时执行它们；工具市场检查保持启用。用量日志目录现会触发主线 Web 检查，预览与主线均执行请求诊断和回执状态回归。

| 验证范围 | 实际结果 |
| --- | --- |
| [修复提交的主线 CI](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47839404461) | 快速检查、Web 错误处理与 Go 生命周期任务全部成功。HTTP 客户端 23 项、通知 6 项、原生详情 12 项、回执状态 6 项通过，共 47 项；类型检查通过。 |
| 缺陷复现与云端预检 | 临时恢复旧摘要实现后，429／502 后取消的列表和详情共 4 项按预期失败。恢复修复版并启用工具市场检查后，379 项定向测试通过。沙箱两次额外类型检查被 `SIGKILL` 终止；同一源码在主线和下方发布构建中均通过类型检查。 |
| [固定源码的官方构建](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47847431732) | 283 项 Web 测试、类型检查、全球版与大陆版构建通过。首屏 gzip 为 512,732 字节，低于 786,432 字节预算；归档 535 个文件的摘要与云端预验包完全一致。 |
| 两节点部署回读 | 主节点切换与备用目录更新完成，完整安装清单通过；每节点 8 项文档／入口资源回读通过，隐藏的大陆 HTML 入口继续返回 404。备用节点公开请求沿用到主节点的代理，本地制品另以完整 manifest 和链接核对。 |
| 独立浏览器复查 | 新版本首页和 Sign in 入口正常显示，实际加载 `index.ef695ba6a3.js`；未观察到站点自身 JavaScript、资源 404 或 chunk 错误。4 条扩展来源日志单独记录。没有登录后的日志页或真实供应商调用验收。 |
| 仓库清理检查 | 删除旧 Web 部署工作流、2 份固定历史重放脚本及 12 份旧影子入口资料。22 项工作流合同测试通过，剩余 18 个 workflow 的 YAML 解析通过，文档与额外链接检查通过。 |

现网 Web 由 `0ce5fce5` 更新为 `6effeee0`。Core、Extensions 进程和 Nginx 配置在本次切换前后相同；上一版槽及其静态资源保留。经既有 DB-IP 标记处理后的全球版 HTML 与预期摘要一致，大陆版完整文件和入口资源也已核对。包版本采用 `0.1.0-preview`，来源身份以完整提交、manifest 和实际资源摘要确认。

本次只读日志窗口为台北时间 16:00 至 23:32。主节点检查 383 条、备用节点 24 条，均未达到 2,000 条的截断上限；55 条账务阶段观测全部首次返回成功，事件名中的 retry 不代表发生重试。主节点 3 条、备用节点 1 条请求失败事件及各自的 finalize 失败事件均发生于 16:14 附近，仍为上游 429 或取消、供应商完成回执缺失、结算待确认。这两类事件可能属于同一请求，不相加计为失败请求数。该窗口内没有观察到更晚的匹配失败或其他 ERROR／WARN／panic 标记；这不证明历史未知费用已结算。

过时的影子入口操作资料已按[归档索引](archive.md)保留固定 Git 原文，EPay 5004 等资金配置回执继续可追溯。旧影子入口的 503 来自 Arch 主机上既有 vhost 的显式阻断，主站返回 200；本轮仓库清理没有修改生产 DNS、ACL、或旧入口配置。没有连接生产数据库、创建生产订单或发起真实付费模型调用。历史未知用量继续等待权威回执。详细版本、失败记录、部署和清理范围见[本轮验证记录](https://github.com/TokenNotIncluded/lmm-api-source/blob/51325aec60f5824ffc05dd3b60949e8283383852/docs/reports/request-diagnostics-2026-12-07.json)。

### 全球首页恢复、LMM 中继边界与 429 修复（2026-12-07，台北时间）

本轮已提交、推送并部署。Web 使用 [`4895d15a`](https://github.com/TokenNotIncluded/lmm-api-source/commit/4895d15abbd4e150e26a6a8791309c94549a5794)；Core 在现网已验证基线上加入 [`d03c3140`](https://github.com/TokenNotIncluded/lmm-api-source/commit/d03c31408160b83cf1ab07fc553b2650589f6e46)，部署的 scoped revision 为 `35ee48dce1e67f5281c95c78e6b32afcf3405555`。主站和备用 Web、主站 Core 与备用共享 Core 均已回读实际版本。Extensions 保持原部署。

全球首页恢复原有五段展示、模型网格、OAuth／API key 接入步骤和客户端说明；沿用当前账号入口、注册能力、价格页权限及明暗顶栏。CN 继续使用独立构建入口。全球页面不再采用 CN／SSMCP 的简化首页；简体和繁体语言不会切换站点版本。恢复中同时修正章节按钮高亮、hero 离屏后的接入步骤更新，以及浅色主题深色卡片的文字继承。

LMM 的 `/ssmcp` 删除了误指向独立站的挂载浏览入口，MCP 地址和发现文档按当前 origin 绑定；资源地址或授权服务器来自其他站点时不启用。线上发现文档已回读为 `https://api.lmm.best/mcp`，授权服务器同属 LMM。新的同站挂载浏览页面由另一个正在进行的任务补齐，本轮未把尚未上线的页面当作已有功能，也没有覆盖其进行中的源码。

应用日志确认上游返回过 429，部分请求随后取消，且没有最终用量回执。Core 现在保留上游 429 与有效 `Retry-After` 的剩余等待时间；日志列表和详情同时显示限流／取消原因与回执状态。没有把 429 当作未受理证明，没有自动重放这类未知请求，也没有将未知费用改写成零或已结算。

| 验证范围 | 实际结果 |
| --- | --- |
| 官方云端构建 | [Web](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47802636076) 与 [Core](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47797127967) 成功；Web 类型检查、定向回归、双版本构建与首屏预算通过。 |
| Core 回归 | 四协议 429／等待时间、缺失或过期等待时间，以及 PostgreSQL 中保留预留金额且不重放的三个新增用例均实际匹配并通过。 |
| 独立 Chromium 验收 | `57bd50f5` 上 13 个功能场景通过，覆盖桌面／手机、明暗、减少动画、全局与 CN、同源发现；无意外页面错误或横向溢出。该版发现的浅色卡片问题未被视为通过。 |
| 最终视觉修正 | `4895d15a` 仅增加一条局部前景色声明；4 个定向场景与截图复验通过，对比度从 1.08:1 提升到 16.13:1。未声称在该提交重跑完整 13 场景。 |
| 线上切换与恢复证据 | 两节点 Web 各 9 项文档／新旧资源回读通过；运行中 Core 可执行文件摘要与制品一致，readiness 为 ready。新旧 schema manifest 相同，配置摘要不变，旧槽及前一代静态资源保留。 |
| 清理 | 两节点移除本任务已完成验证的临时归档，共 99,525,212 字节；保留已安装版本、回滚槽和文本验收记录。 |

完整版本、构建身份、浏览器失败与修复、线上回读摘要见[本轮验收记录](reports/global-home-receipts-2026-12-07.json)。浏览器后台为本地只读 fixture；没有执行生产注册、支付或真实付费模型调用。供应商限额及历史未知用量仍以供应商实际回执为准。本节取代下方较早发布记录中对全球首页精简状态的描述。

### 产品入口与流量购买精简（2026-12-07，台北时间）

本轮已部署。Web 使用 [`3e19ff86`](https://github.com/TokenNotIncluded/lmm-api-source/commit/3e19ff86b396ed588c8713939677a20e252ce45d)，Extensions 使用 [`96740252`](https://github.com/TokenNotIncluded/lmm-api-source/commit/96740252358634aa213af20143f869efeab14169)；两者的 Extensions 源码目录一致。主站已切换，边缘节点的备用 Web 目录也已按 manifest 验证并更新，公开请求继续转发到主站。本轮未部署 Core，保留同一主分支中的并行 Core 工作。

全球首页收成一个静态主视觉与直接入口，移除三步接入、Pi／DSH／Codewhale 安装代码、重复推广、五段展示和画布／手势跳转，删除 41 个独占的旧实现、测试与素材文件。共享顶栏跟随明暗主题。大陆版没有营销首页：未登录进入登录注册，登录后默认进入 SSMCP，只保留流量商品、本人订单与支付所需流程；账号恢复、OAuth 回调和法律同意继续可达。

大陆商店通过 `/api/ssmcp/store` 的显式买方路由复用现有 Store/Core 订单状态机。受信配置限制商品、店铺、规格和卖方，订单进一步核对当前个人买方；列表先过滤再计数和分页。会员订单恢复与游客购买能力分开，保留原请求键和登录前选择的规格、数量。创建或恢复后的结果卡显示订单冻结的数量与总额，当前商品改价不会重算待付订单。

日志筛选保留手机抽屉关闭后的错误提示，并避免旧页码重复请求。用户管理移除重复筛选提交；渠道操作的键盘顺序与视觉一致，删除排最后；设置空搜索显示可访问项目；运维重试显示安全错误与进行中状态。后端删除已无消费者的助手依赖工厂和已删除 SQL 函数的过期授权，保留仍处理实际请求或历史订单恢复的代码。

| 验证范围 | 实际结果 |
| --- | --- |
| 固定源码构建 | [Web CI](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47717242424) 与 [Extensions CI](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/47713371220) 均成功，发布包逐文件和摘要校验通过。 |
| 最终产物 Chromium | 19／19 通过：13 项首页、导航与订单流程，6 项手机／桌面和明暗顶栏；无页面异常或横向溢出。订单丢响应恢复只创建一次，保留权威总额。 |
| 后端与数据库 | Go 定向 12 项及 Store、webcompat 整包测试通过；隔离 PostgreSQL 18.7 的 1 个顶层与 4 个子测试通过，覆盖买方、卖方、规格、分页和冻结订单。 |
| 路由与资源保留 | 真实 Nginx 5 项通过，覆盖 22 条允许路径和 14 条反例；资源保留 Python 7 项通过。旧、新两版入口脚本在源站均返回 200 且摘要匹配。 |
| 生产只读检查 | 外网 10／10 通过，核对页面、订单深链、入口脚本、认证错误及未挂载接口。当前观测出口为全球版；大陆行为由隔离 Nginx 与浏览器场景验证。 |

两台节点合计删除 81 个已确认无引用的历史发布和上传目录，清理时观测到释放 3,571,548,160 字节，约 3.33 GiB。本轮产生的额外上传暂存件也已删除。运行中的版本和库、上一版回滚资料、密钥、用户数据及唯一的业务／数据库恢复材料保留。旧静态资源分别按全球版和大陆版命名空间管理，并在后续更新淘汰脚本拥有的更早一代。

本次切换保留生产既有的 DB-IP 署名；原始 manifest 和插入精确 81 字节后的完整 HTTP 页面分别校验。Nginx 重载后先等待新接口返回正确认证结果，再继续验收。生产检查均为只读，没有创建生产订单、发起实付或执行生产数据库迁移。完整版本、摘要、检查与清理数据见 [本轮发布记录](reports/product-simplification-2026-12-07.json)。

<a id="settings-affinity-2026-12-07"></a>

### 设置保存与亲和容量修复（2026-12-07，台北时间）

18 个普通多字段设置表单现通过已有批量接口保存，保留草稿、敏感字段语义和版本冲突检查。直接调用仍会收到保存失败；页面事件处理已显示的拒绝，同一错误只通知一次。反馈按钮进入保存栏的实际布局槽，手机窄屏下不再覆盖输入或操作按钮。钱包与渠道的未知金额保留未知，真实零值仍显示零。[Web 修复](https://github.com/TokenNotIncluded/lmm-api-source/commit/c3d8e3b66f4969f510da0a555520b8acfcb651f8)

反中继保留有序 PUT：关闭时先停用，开启时最后启用。有后续写入时，确认后等待自身回读并复核权限；全部写入已确认后，回读失败仅报告刷新问题。刷新失败、权限撤回、外部配置替换或会话销毁会停止余下写入；已确认字段不因重试再次提交，未保存草稿和保存期间的新编辑继续保留。[顺序保存修复](https://github.com/TokenNotIncluded/lmm-api-source/commit/a51f55f3d4eb8c62dccf24fed27b3b29d6dcb901)

Core 91→92 在同一发布事务中应用亲和缓存容量。降低上限立即裁剪，旧 Binding 完成时读取当前已发布容量；禁用或移除已发布策略后清空缓存并停止新写入。没有持久发布记录时保留 bootstrap 行为。发布与缓存写入共用事务协调，复制事务的旧快照冲突会完整回滚。升级保持其他旧数据和权限，由 owner 授权的显式离线过程执行；普通启动不执行 DDL。[Core 修复](https://github.com/TokenNotIncluded/lmm-api-source/commit/18bf3148a13af22b77265409b04952e786b1ca5f) · [升级说明](channel-affinity-capacity-upgrade.md)

| 固定源码的开发验证 | 实际结果 |
| --- | --- |
| 完整 Web 测试 | `a51f55f3` 上执行 `LMM_WEB_TEST_JOBS=4 bun run test:web`：674 个源码测试文件、6 个脚本测试文件，共 4,881 项通过、0 项失败、0 项报告跳过。运行前后 2,468 个输入文件摘要一致。 |
| Web 类型、lint 与构建 | `bun run typecheck:web`、`bun run lint:web`、`bun run build:web` 全部退出 0；lint 为 0 errors、392 warnings；full 与 ssmcp 两个版本构建通过。 |
| 反中继及共享保存定向回归 | 新真实组件 8 项、既有草稿生命周期 18 项、共享保存／刷新 27 项通过。 |
| PostgreSQL 18.7 | 28 次定向测试执行通过，包含 4 种升级状态、发布／旧请求并发、回滚、ACL、复制及新装合同，也包含辅助测试。catalog capture 与 manifest CLI 另各 1 项通过。 |
| 隔离 Chromium：普通设置页 | 实际页面接合成 API；反中继流程另由组件回归覆盖。桌面／手机、亮／暗主题及失败交互共 6 个场景通过，留存 15 张截图；页面异常和反馈入口遮挡为零，键盘焦点恢复通过。 |

命令、输入摘要、测试计数、失败摘要及原日志哈希见[本次验证回执](reports/settings-quality-2026-12-07.json)。Web 原有 392 项 lint 警告仍保留。Core 非测试 Rust 库已编译，所列定向测试目标已执行，`cargo fmt --all --check` 通过；完整 Rust lib-test 两次在编译阶段收到 `SIGKILL`，未执行完整库测试和旧 lib-only 升级链，本轮未运行 Clippy。以上属于云端开发验证，生产部署、数据库升级与最终生产组合的独立业务验收未执行。

### 产品能力退役

控制台侧栏的「使用 AI」改为「数据分析」，包含总览、模型仪表盘、用量日志和排行榜。内置 AI 助手、AI 客服、绘图工作台、对话记录及待办下线。首页移除「前沿 AI 技术观察」和「接入时需要帮忙？」，底部 Logo 统一由公共页脚显示。独立 About 页面与导航、配置和 WebMCP 引用已移除。人工工单、接入指南和程序化模型 API 保留。

Web 路由、控制台导航、助手工具和 API 停止提供订阅及其重置、兑换码、充值及商店优惠码、红包、邀请与推荐返佣和 io.net 模型部署。新流量仅使用已有授权的付款账户钱包。仅允许订阅付款的旧偏好不会产生钱包扣款。旧订阅用量按原请求归属保留。已冻结的充值和商店订单沿用原金额及回执。签到、普通充值、取货验证和模型目录继续走各自的入口。

普通注册保留，新注册不绑定邀请码，新收款不产生推荐返佣。已存在的返佣按原授权领取，历史退款按原凭据追偿。生产切换要核对支付商的存量续费合同、未结订阅付款与已有 io.net 实例。测试与生产部署分别核对。

### 插件开关与错误通知修正（2026-12-02，台北时间）

SSMCP 中继订单接口现由 `ssmcpd` 自身的启用状态控制。关闭该插件后，即使 `store` 和 `toolmarket` 仍启用，订单读取、确认和退款请求也会在认证前返回 `503 / STORE_UNAVAILABLE`；重新启用后恢复正常认证，再次关闭立即阻止新请求。依赖检查继续由插件管理器负责，共享管理入口保留既有的多插件归属规则。

Web HTTP 客户端现读取 Core 响应内的 `error.message`，用于 HTTP 错误和 `200 + success:false` 的业务失败通知。通知标识包含业务错误码及说明，同一失败继续合并，说明不同的失败分别显示；Core 与旧格式响应对同一失败产生相同标识。响应数据、失败传播和既有认证处理保持原有语义。[修复提交](https://github.com/TokenNotIncluded/lmm-api-source/commit/e8c0de1f6cf655642bb5ec126fce2fbe5a0a80c2)

| 云端开发自测范围 | 固定源码与证据 | 实际结果 |
| --- | --- | --- |
| Go 中继与插件生命周期 | `7783e977` · [具名回归](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46909321416/job/143560688199) | 插件关闭、开启、再次关闭的 3 个阶段，以及既有退款认证和共享入口测试通过；合计 3 个顶层测试、11 个子测试通过。Go 格式检查通过。 |
| Web HTTP 客户端与通知 | `7783e977` · [Web 检查](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46909321416/job/143560688163) | HTTP 客户端 23 项、通知标识 6 项测试通过，0 项失败；Web 类型检查通过。 |
| 工作流与调度合同 | `7783e977` · [快速检查](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46909321416/job/143560102594) | 22 项工作流拓扑测试、5 项调度测试、Actions 定义检查及 Core 格式检查通过；[组合运行](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46909321416) 整体为 `success`。 |

现有主线快速检查已加入按相关路径触发的 Go 与 Web 任务，并明确检查三个 Go 测试均有通过记录。[路径过滤修正](https://github.com/TokenNotIncluded/lmm-api-source/commit/7783e97731096494a15f298d9c5058989b30acb0) 只调整退款回归测试的文件名。以上记录属于本批云端开发自测；生产部署和独立业务验收仍按各自版本核验。

### 代码质量修正与云端验证（2026-12-02，台北时间）

本轮修正三处跨层状态错误。插件卸载以 `ErrPluginEnabled` 和 `errors.Is` 识别“仍在启用”的状态，保留既有 `409 / PLUGIN_ENABLED` 响应；错误文案相同的其他错误不会被误分类。空配置、仅含 `params` 及默认去重选项的简单 GET 继续共享在途请求；带其他显式配置的 GET 独立执行，保留各自的超时、取消、认证和错误处理配置。亲和缓存命中时同步规则名称，使规则改名后的统计与按规则清理使用同一归属。[插件错误身份](https://github.com/TokenNotIncluded/lmm-api-source/commit/48d913804c633a4fd04c3590876740b31a5f409f) · [GET 请求配置](https://github.com/TokenNotIncluded/lmm-api-source/commit/020cc1eb0919bf965af78c6f1f6edb0ab0e9263e) · [亲和规则归属](https://github.com/TokenNotIncluded/lmm-api-source/commit/b537bf9b1f266be6910cf5c7f014d13d97c9edcc)

| 开发自测范围 | 固定源码与证据 | 实际结果 |
| --- | --- | --- |
| Core、Go 与恢复 | `b537bf9b` · [组合运行](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46895527456) | 8 个 Rust 分片、Clippy、Go 合同与竞态检查、Store/support PostgreSQL、跨语言事件恢复及服务边界检查通过；原生 protobuf 容器与财务导入通过。组合运行整体为 `success`。 |
| Web 与隔离浏览器 | `a5e3a4d0` · [Web 复验](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46896053913) | 类型检查、32 个指定测试文件（436 项通过、0 项失败）和生产构建通过；隔离 Chromium 注册、钱包与同请求结算场景通过。其中 HTTP 客户端的 21 项测试全部通过。 |

本次新增的插件错误身份测试及其四个子用例、启用中卸载的无副作用断言、亲和规则改名后的统计与清理用例均有具名通过记录。Go 竞态步骤记录 1,409 个顶层测试和 1,950 个子测试通过，98 个顶层测试因隔离 fixture 条件跳过；另有 6 个包无测试文件。顶层与子测试分别统计；各 job 的跳过项及条件未执行项见原日志，后续数据库步骤成功不改变前述跳过记录。[插件具名回归](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46895527456/job/143510865259) · [亲和具名回归](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46895527456/job/143510865024)

此前 Web 门禁未列入 `http-client.test.ts`，本轮已将其加入现有测试清单。已核对 `b537bf9b` 与 `a5e3a4d0` 的 `services/core`、`services/extensions`、`apps/web` 目录 Git tree SHA 一致，后一个提交仅增加这一门禁项。Core/Go 验证证据绑定 `b537bf9b`，Web 验证证据绑定 `a5e3a4d0`。[门禁补齐](https://github.com/TokenNotIncluded/lmm-api-source/commit/a5e3a4d0048580b58e7a0799611f81f61b19a3a1)

2026-12-02 时确认：下调亲和缓存 `max_entries` 后，持续命中已有映射的路径仍可能保留超出新上限的条目；当批未修复。后续修复及配置发布、旧 Binding、bootstrap、禁用与回滚验证见 [2026-12-07 记录](#settings-affinity-2026-12-07)。本段保留当时结论，原批次测试及生产状态不追溯变更。

### 本轮维护与回归验证（2026-12-02，台北时间）

本轮已修复工具市场的 Go 方法重名、OAuth registry schema 检查与回归夹具，并更新 7 个 Rust、3 个 Go、1 个 Web 直接依赖及对应锁文件。工具链、固定 Git 依赖和 Go 本地 replace 保持原值；一次性依赖解析工作流已移除。[编译与边界修复](https://github.com/TokenNotIncluded/lmm-api-source/commit/4ccba1935059a1d12e00bd02efbaa5b10302baf0) · [回归夹具修复](https://github.com/TokenNotIncluded/lmm-api-source/commit/e4e038ae0a202300ff238e1d4ee8d38e3b79291a) · [依赖更新](https://github.com/TokenNotIncluded/lmm-api-source/commit/867939ee0264fb0aa8f3e99352d5fb8c5eb0ec03) · [Rust 依赖说明](rust-dependencies.md)

| 开发自测范围 | 固定源码与证据 | 实际结果 |
| --- | --- | --- |
| Core、Go 与恢复 | `867939ee` · [组合运行](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46881655997) | 8 个 Rust 分片、Clippy、Go 合同与竞态检查、Store/support PostgreSQL、跨语言事件恢复及服务边界检查均通过。原生 protobuf 容器与财务导入也通过；忽略与跳过范围保留在各任务日志中。 |
| Web 与隔离浏览器 | `eb0d35f9` · [Web 复验](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46884012168) | 类型检查、31 个指定测试文件（415 项通过、0 项失败）和生产构建通过。隔离 Chromium 场景通过，同请求的钱包结算与日志一致，保留额归零，页面检查无问题。 |

组合运行的整体结论仍为 `failure`，其唯一失败 job 来自两项未同步页面布局的 Web 测试。后续修复让测试区分启用开关与字段标题，并从用户行的 Actions 菜单读取日志链接；保留必填 API key、草稿保护及数字形式用户名的精确断言。修复提交只改两份测试文件，后台源码与锁文件内容和 `867939ee` 相同，因此后台结果按原版本复用。[Web 测试修复](https://github.com/TokenNotIncluded/lmm-api-source/commit/eb0d35f97c17a728a82c04bf043c1dfdfa9443b8)

此前 [首轮](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46870022150) 的 63 个失败用例已在 [第二轮](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/46875654192) 通过；第二轮仍因一项 Rustfmt 布局差异失败，该格式问题已在本轮消除。各次原始失败结论保留，以上开发自测不替代最终生产组合的独立业务验收。

本轮主机检查读回的 Core 候选为 `ef8f0576577baf5bfc4fbea735dcab553923a9ae`，组件数为 90；本轮源码提交尚未部署。Ubuntu 已移出不兼容的退役 sudoers 规则，修复 hosts 与 cloud-init 主机名别名，两套 visudo、主机名解析和非交互 sudo 检查通过。工作区五个历史点目录已归档，用户原有 35 项暂存或未暂存改动保持完整；可再生缓存清理后的即时可用空间增量为 434.5 MiB。运维与清理回执保留在父项目的 `out/coordination/tasks/cleanup-runtime-47633496/`。

实时管理页尚未取得可验证的逐笔记录。此前渠道 #10 的两笔零收费关闭保留原回执，本轮没有重放；渠道 #54 的 24 笔历史请求仍缺可信供应商终态用量，继续保持 `UNKNOWN`。本轮测试使用隔离数据和合成上游，真实供应商调用为 0，不改变历史资金结论。

### 既有架构基线（2026-11-26）

截至 2026-11-26（台北时间），原生渠道和控制台的整合候选 E 已合入主线，渠道标签草稿和编辑器焦点修复也已合入。生产切流仍缺最终停写快照、资金对账和恢复回执。以下结论基于源码与已有验收记录，目标主机的实际版本以带时间的生产回执为准。[主线 04eb2fce](https://github.com/TokenNotIncluded/lmm-api-source/commit/04eb2fce5fc549e53b5ddd5933ba10db63feb0d7) · [整合 PR #18](https://github.com/TokenNotIncluded/lmm-api-source/pull/18)

### 路由可靠性与渠道亲和

管理员在渠道设置中预览变更，确认后按原版本发布。Core 在同一份路由配置中读取重试、探测、亲和及全局模型策略。一次重试最多产生两次上游尝试。外部服务可能已经接受请求或客户端已收到流数据时，沿用原请求的重放和结算约束。探测显示模型目录的可达性，推理与结算另行验收。

共享 PostgreSQL 保存渠道及凭据的系统停用记录、探测租约和亲和摘要。隔离 PostgreSQL 18.7 验证了两条连接竞争时只有一个租约持有者，过期租约与旧路由版本的回写均为零行。缓存已验证跨连接读取、容量上限、按规则清理、TTL 与数据库重启。Core88 至 Core89 的结构变更须经显式升级。影子节点的生效版本和 17 条渠道的实际推理与结算证据仍按上线记录核对。[Core 路由](../services/core/src/routing.rs) · [升级入口](../services/core/src/core_schema/upgrade/route_runtime.rs)

在源码 `87fee2f1` 的 PostgreSQL 测试中，合成上游给亲和渠道返回 401 后，Core 向备用渠道重新派发，账本只记录一次最终结算。第二个节点随即复用了成功渠道；禁止重试的规则只派发一次。#52 形状的普通保存保留了目标编号、顺序和价格。同轮 Web 完整测试及生产构建通过。该次 Core 库测试有一项 WebSocket 握手返回 503，记录保留在原提交的日志中。[Core 测试日志](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/45820849650/job/139912720900) · [Web 构建](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/45820849650/job/139912720982)

### 账号与 Key

固定候选上已有账号密码、OAuth 回调与拒绝、会话刷新、Passkey 和旧 Key 的分项证据。五个 public client 各有独立开关和授权额度。

3 个旧 OAuth 刷新家族仍为 `BLOCKED_OAUTH_CONTINUATION_REQUIRED`。用最终同源快照验证已有账号登录、跨重启恢复和 Key 权限。缺刷新 Cookie、旧 MFA 恢复码、特殊 Key 重签和其他 Passkey 格式仍有缺口。Google 登录按决定等正式域名确定后再接，届时需重新核对回调 URI。[身份与权限](core-identity.md) · [会话恢复记录](https://github.com/TokenNotIncluded/lmm-api-source/blob/de5a79ecb140202d54fa6e6e326e848258a9bef1/docs/reports/lmm-auth-session-recovery-2026-11-19.md)

### 计费与历史权益

Core 固定付款方、报价与请求合同，负责预留和最终记账。隔离 Core、Go 和 PostgreSQL 已验证重复通知只入账一次。固定制品验证了流式中断后保留预留、沿原合同恢复结算。

停写后逐户核对钱包、欠额、推广余额、托管、订阅、订单和 Key。历史对账仍有 81 笔充值缺字段、13 笔 EPay 缺冻结付款快照、3 笔孤儿记录。另有 3 笔合计 USD 4.44 的旧订单待确认归属和支付方终态。60 笔历史订阅订单保留 `UNKNOWN`，15 份非活跃订阅待复核。各组记录须按原始标识匹配。[历史支付义务](legacy-payment-obligations.md) · [未决负债核对](legacy-pending-liability-reconciliation.md) · [计费合同](model-billing.md)

### 钱包、订阅与商店

旧订单按成交时冻结的渠道与条款恢复。Go 保存订单、通知和重试状态，经 Core RPC 请求入账。固定组合已覆盖人民币模拟充值、付费提货邮件及部分商店购买、退款和重放。钱包显示仍按付款与账本原单位核对。[钱包历史](wallet-history.md)

分开验收“接收旧单回调”和“开放新 checkout”。钱包渠道 5001/5003 共用商店，切换前须按订单归属核对旧 Go webhook 和新回调。5004 EPay 的旧折扣和固定比例差异待处理，5002 测试订阅有独立开关。补齐外部商店退款的原交易、通知/查询、收入回冲、重启恢复，以及各 provider 的订阅周期、取消和续接。钱包 [PR #19](https://github.com/TokenNotIncluded/lmm-api-source/pull/19) 的展示修复按其最终提交另验。[支付网关](payment-gateways.md) · [资金合同](payment-money-contract.md)

### 渠道与模型

固定 Core、真实 HTTP/PG 与合成上游验证了 OpenAI Chat、Responses、Anthropic、Gemini 四种非流式调用的 Key 生命周期。候选全部不兼容时零派发、零预扣。渠道支持多 Key 选择快照及 Sub2API 余额观测。[Key 与协议](https://github.com/TokenNotIncluded/lmm-api-source/blob/de5a79ecb140202d54fa6e6e326e848258a9bef1/docs/reports/lmm-channel-key-protocol-2026-11-19.md) · [请求选路与结算](reports/lmm-request-aware-http-2026-11-19.md)

按客户端协议、上游协议和输出模式逐格验收。Responses HTTP 连续性与 compact 已有固定输入的独验。WebSocket 生产接线、hosted tools/fileData、独立 TTS/STT/translation、双向 Realtime、异步视频/音乐仍有缺口。`/api/task`、`/api/mj` 仍提供历史读取。旧合同缺少快照时，管理员日志将所选 Key 记为 `unknown`。供应商异步执行和日志闭环见 [#853](https://github.com/TokenNotIncluded/lmm-api/issues/853)。[协议转换验收](quality.md#协议转换验收)

### 控制台与扩展

主线已有渠道筛选、批量操作、编辑器和权限导航。现有浏览器收据标明角色、视口和使用的后端。历史商品、库存、订单和收据保留；新商店由独立 GitStore 服务与 Core 资金账本协作完成。[GitStore 使用与验收](gitstore.md)

管理员统计/财务页、时区和 CSV 仍须与旧口径逐项对照。GitStore 的浏览器、独立后端和 Core 资金验收须绑定同一组版本与收据；生产启用仍按离线升级与切流合同执行。管理员审核、助手/MCP/工具/HumanGrant 也各需最终组合回执。[站点财务来源](site-finance-source.md) · [GitStore 资金与升级合同](core-git-store.md)

## 首发范围

首发要让既有用户继续使用账号和 API Key，能够调用文字、图片模型，按实际用量结算，使用含人民币在内的钱包充值，完成商店购买、库存交付、提货、退款，并承接订阅和既有权益。允许重建旧商店商品、库存及工具市场内容。已有订单的付款、退款和持续权益须保留原始依据。8 个在用模型已书面延期，Gemini 音频延期，zcall 更新留到下版。[在用模型延期清单](launch-scope-in-use-deferral.md) · [产品要求](https://github.com/TokenNotIncluded/lmm-api/blob/main/recipes/lmm-api/PRODUCT_REQUIREMENTS.md) · [支付矩阵](https://github.com/TokenNotIncluded/lmm-api/blob/main/recipes/lmm-api/PAYMENT_PARITY.md)

## 验收状态

正式切流需在同一冻结候选上取得以下回执。

1. **备份与恢复。** 在同一冻结点取得 Core 与 8 个 Extensions 数据库的完整备份，实际恢复并核对持久化状态、权限和服务读回。旧在线副本、单库回归和旧快照 `FINAL_20261111T120751Z` 各有自己的验证范围。[离线升级](upgrade-offline.md) · [生产预检](core-cutover-preflight.md)
2. **停写与开账。** 固定最终来源，生成同源身份、Key、钱包与旧权益预览，由 owner 审核并显式提交。逐笔保留差额和未决义务，记录目标账本与来源的对应关系，再验证运行账户权限和单一资金写入者。[财务开账](legacy-financial-opening.md) · [生产验收合同](https://github.com/TokenNotIncluded/lmm-api/blob/main/recipes/lmm-api/PRODUCTION_ACCEPTANCE.md)
3. **数据兼容与回退。** 新 reader 可读旧 D 的请求合同。D 的严格 reader 会拒绝带 `credential_selection` 的新合同。第一份新合同写入后，回退下限是能读该字段的版本。若须保留 D 的窗口，先交付 reader-only 版本、升级所有读取方，再批准新 writer。CBC 回退另有未决约束。保留原始合同字节与摘要。[旧候选的兼容性说明](https://github.com/TokenNotIncluded/lmm-api-source/blob/04eb2fce5fc549e53b5ddd5933ba10db63feb0d7/docs/progress.md#当前状态)
4. **发布与目标主机验收。** 对同一组 Core、Extensions、CLI 和静态 Web 固定源码、依赖、制品、签名及安装清单，核验 CI、目标主机安装、启动、路由与恢复。候选 `a9fab477` 已有自身的 CI 和三档资源记录。新组合还须验证长稳、容量、故障恢复、各角色与窄屏浏览器、CLI 授权续接和多平台分发。[打包与分发](release-architecture.md) · [独立业务与资源验收](quality.md#独立业务与资源验收)

<a id="core-88-候选"></a>

### Core 88 的合并与验收

Core 88 已于 2026-11-26 合入源码主线。真实 PostgreSQL 检查覆盖每周优惠只发一次、导入领取历史时关联原券，以及撤回管理员权限后停止执行。最终制品验收和生产切流仍按上面的门槛单独核验。[合并提交](https://github.com/TokenNotIncluded/lmm-api-source/commit/afd4ddabfa457ecd3ce9c0e5fa562d3ad6b07a83) · [优惠与权限检查](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/45656487085/job/139354447415) · [导入与账本检查](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/45656487085/job/139354447020)

[PR #16 的冻结提交 eb1cdcf6](https://github.com/TokenNotIncluded/lmm-api-source/tree/eb1cdcf6acce9a5d32ae83d3bde7ff69b9e6371d) 纳入每周优惠的持久决定、领取和 owner 历史导入，导入关联原券。管理确认绑定会话、权限及原草稿，结果未知时查询原操作。候选修复了首位 owner 种子检查、支付测试 schema/运行角色、私有技能取消和重置链接脚本的回归。已记录的隔离 PostgreSQL、Web 和合成浏览器检查各自绑定候选输入。专用支付长流程仍被忽略，最终制品与完整 CI、真实支付恢复、全域迁移和资源验收仍待核对。正式安装版本的组件数由目标二进制的 `lmm-core schema-manifest` 读回。安装与升级说明见[开发指南](development.md)。[候选原始记录](https://github.com/TokenNotIncluded/lmm-api-source/blob/eb1cdcf6acce9a5d32ae83d3bde7ff69b9e6371d/docs/progress.md#core-88-整合候选2026-11-23开发验收中)

冻结提交 `eb1cdcf6` 的身份协议检查有一项失败。升级测试的父进程在子进程写完监听地址前读到了空文件。修复改为写完后再原子重命名。两个 Rust 进程的复现验证了回环请求。随后，包含修复的真实 PostgreSQL 任务通过了原先失败的升级用例。[此前的回归修复记录](https://github.com/TokenNotIncluded/lmm-api-source/blob/eb1cdcf6acce9a5d32ae83d3bde7ff69b9e6371d/docs/progress.md#L5-L11) · [失败的数据库检查](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/45656486910/job/139354444972) · [就绪文件修复](https://github.com/TokenNotIncluded/lmm-api-source/pull/28) · [修复后的数据库检查](https://github.com/TokenNotIncluded/lmm-api-source/actions/runs/45668322996/job/139396434667)

## 证据入口

| 需要追查的事实 | 从哪里查 |
| --- | --- |
| 单次请求从派发到扣费、流式中断怎样恢复 | [请求选路实测](reports/lmm-request-aware-http-2026-11-19.md) · [固定制品的恢复收据](https://github.com/TokenNotIncluded/lmm-api-source/blob/51325aec60f5824ffc05dd3b60949e8283383852/docs/reports/lmm-launch-validation-2026-11-21.json) · [Responses 连续性](responses-continuity.md) |
| 旧账号、订单与账本由谁接手，最后一次核验了什么 | [会话恢复](https://github.com/TokenNotIncluded/lmm-api-source/blob/de5a79ecb140202d54fa6e6e326e848258a9bef1/docs/reports/lmm-auth-session-recovery-2026-11-19.md) · [旧付款证据](legacy-provider-verification.md) · [原始私有回执目录索引](https://github.com/TokenNotIncluded/lmm-api-source/blob/04eb2fce5fc549e53b5ddd5933ba10db63feb0d7/docs/progress.md#证据入口) |
| 历次成功、失败、忽略和未运行分别属于哪个版本 | [精简前的完整原文](https://github.com/TokenNotIncluded/lmm-api-source/blob/04eb2fce5fc549e53b5ddd5933ba10db63feb0d7/docs/progress.md) · [逐项验收矩阵（REL、AUTH、MODEL、SUB、PAY、STORE、APP、CLI、CHECK 等）](https://github.com/TokenNotIncluded/lmm-api-source/blob/04eb2fce5fc549e53b5ddd5933ba10db63feb0d7/docs/progress.md#验收状态) · [历史资料索引](archive.md) |

## 范围与维护

本页只更新会影响用户、验收或切流决策的变化。记录结论时附上具体提交、运行环境和证据入口，区分开发自测、独立验收、主线合并及生产回读。逐次执行日志、私有数据与凭据留在相应受限证据位置。
