# GitStore 商店与自动发货

GitStore 为文本、文件和一次性库存提供下单、兑换与自动发货。商家在 `/store/git` 创建商品，买家确认报价或输入兑换码后，从本人订单领取内容。本文说明集成合同、配置和验收方法；具体版本与完成证据统一记录在[项目进度](progress.md)。

后端源码位于独立项目 [LIghtJUNction/gitstore](https://github.com/LIghtJUNction/gitstore)，提供 Go 库和 CLI。本集成采用已发布的 [v0.1.0](https://github.com/LIghtJUNction/gitstore/releases/tag/v0.1.0)，LMM 通过 [go.mod](../services/extensions/go.mod) 与 [go.sum](../services/extensions/go.sum) 锁定依赖，将库嵌入现有 `lmm-extensions` 进程；独立 CLI 可用于显式初始化，也支持其他宿主集成。独立项目的发布、LMM 集成验收和生产启用分别核对。Extore 的历史来源与处理方式见[归档说明](extore.md)。

## 数据与权限归属

| 内容 | 权威位置 | 使用规则 |
| --- | --- | --- |
| 当前用户、会话、个人 age 公钥 | Core | 每次请求重新授权，由同一响应给出用户 ID 与 `age_public_key` |
| 商品、库存、兑换券、订单与交付记录 | 私有 bare Git 仓库 | 同一提交记录兑换券消耗、库存归属和交付；并发写入使用条件更新 Git ref |
| 钱包、付款证据、手续费与分账 | Core 账本 | Go 调用专用 RPC，不读取 Core SQL，也不自行扣款或生成已付款事实 |
| 库存与文件密文 | 私有 Git 对象 | 由独立的平台发货 age 身份加密，交付时同时绑定原买家公钥 |
| 用户身份根密钥、发货私钥、支付服务凭据、商家密钥加密根 | 各自独立的私密文件 | 不进入源码仓库、配置正文、浏览器存储、日志或公开输出 |

Go 宿主从当前 `CoreControl.AuthorizeResponse` 取得账号与公钥，再创建内部 `Actor`。请求正文不能指定另一位买家、任意 recipient 或 `paid` 状态。后台恢复只携带原订单和原授权；用户会话凭据不会写入 Git。入口与资金适配分别见 [Web handler](../services/extensions/internal/webcompat/gitstore.go) 和 [Core bridge](../services/extensions/internal/modules/gitstorefunds/bridge.go)。

所有服务进程须使用同一个权威 Git 数据仓库。独立 clone 各有自己的 ref，不能作为共享库存的并发协调方式。公开源码仓库与私有运行数据仓库分开；运行服务不自动配置远端或推送商品数据。

## 用户公钥与平台托管

Core 使用独立、稳定的根密钥和不可变用户 ID，为现有及新用户派生原生 X25519 age 身份。个人资料以只读、自动换行的文本框显示 `age_public_key`，手机上也能查看完整公钥；复制按钮保留原始完整值。公开目录只返回有效账号的用户 ID 与公钥。用户名、密码和会话更新不改变公钥。私钥由平台托管，用户界面与 HTTP 接口均不提供私钥导出，详见[身份托管合同](core-identity.md#平台托管的-age-身份)。

发货使用另一份独立的 age 私钥。库存及上传文件先加密给平台；订单交付封装同时包含平台与原买家两个 recipient，并绑定订单、用户及文件元数据。历史订单保留创建时的公钥和交付密文。平台能够解开托管密文，返回内容仍须通过当前账号与订单归属检查；公开公钥本身不提供领取权限。

用户身份根密钥、发货私钥和商家密钥加密根都须长期保留并备份。普通启动不生成或替换这些密钥。恢复数据时核对原身份材料与已留存的公开 recipient，按各组件合同处理密钥恢复。

## 商家上架与买家领取

商家页首先显示自己的商品和库存。首次上架直接填写标题、整数 credits 价格和发货内容；已有商品时从发布入口展开表单，选择 Core 实际提供的支付方式。收起再展开会保留尚未发布的输入和文件选择；成功发布后表单收起，回到商品管理。文件先上传取得 `file_id`；有限库存商品先保存草稿，导入库存成功后再发布。创建、上传、导入和发布各保留自己的 `request_key`，中断后恢复原操作；待恢复的发布计划完成前不能收起表单。普通有效账号管理自己的商品，不需要新增开发者资格审批。

“我的商品”显示已发布或草稿状态、价格和当前可交付数量，不限量商品单独标明。商家可以刷新库存，为已有的有限库存商品补货。补货响应未知时保留原商品、原内容与原请求标识，恢复时继续同一次操作；成功后重新查询库存。重复导入包含已售卡密在内的历史内容会整批拒绝，输入保留以便修正。

发货流程由有界步骤组成，每购买一件按顺序执行一次：

| 步骤 | 商家输入 | 交付行为 |
| --- | --- | --- |
| `text` | 一句话或一段说明 | 返回订单内的加密文本内容 |
| `file` | 已上传的 `file_id` | 创建订单专属密文文件，由买家鉴权下载 |
| `unique_stock` | 单独导入的卡密或文本库存 | 原子分配一个未被占用的库存项 |

多个步骤可以组合，例如“说明 → 文件 → 唯一激活码”。流程不执行 shell、任意脚本或商家提供的远程代码。单个流程最多 16 步，单段文本及单条库存最多 32 KiB；库存导入每批最多 1,000 条、原文累计最多 1 MiB。文件默认上限 16 MiB，可显式配置至 64 MiB；文件名、内容类型与大小随订单保存。相同商品的重复库存内容被拒绝，已售库存也不能重新导入。

买家先选择数量与服务端支付方式，读取报价并明确确认，再提交订单。报价展示 credits 总额、手续费和卖家所得；外部付款同时显示实际币种与最小货币单位金额。页面保存恢复所需的原请求标识，不持久保存兑换码、领取明文、私钥或商家支付秘密。响应丢失时先按原请求查询，付款状态未知时仅轮询原订单。

“我的订单”提供文字复制和文件下载。文件下载重新核对当前用户、订单归属及订单内文件绑定；已交付但待分账确认的订单仍可领取原内容。下载不会再次消耗库存，也不会重新执行付款。

售罄、兑换券过期或撤销、付款拒绝和支付暂不可用分别显示对应提示。兑换冲突引导买家先查看“我的订单”中的已有交付，或联系商家核对兑换券；页面保留未完成的输入。

## 兑换券与订单恢复

每张兑换券包含 32 字节随机材料。Git 以摘要索引券，签发回执按平台 age 身份加密。商家可以设置到期时间或撤销未使用券；兑换成功后，券消耗、库存归属和交付进入同一 CAS 提交。缺货、过期或撤销不会产生新交付。

同一买家以相同券和原 `request_key` 重放时返回原订单；换账号或使用新 key 再次消费已使用券会被拒绝。一次消费与多次读取同一份已授权交付分别处理，便于网络中断后重新取货。

| 订单状态 | 买家看到的结果 | 恢复规则 |
| --- | --- | --- |
| `pending_payment` | 支付待确认，可能含受信 checkout 地址 | 保留原订单与库存，后台查询原 Core 命令 |
| `delivered_pending_settlement` | 已交付，分账待确认 | 保留同一交付，重试原授权的完成操作 |
| `fulfilled` | 可领取原文本或文件 | 重复读取返回同一订单内容 |
| `rejected` | 付款确定被拒绝 | 释放库存；原请求保持终态，重新购买需重新报价与确认 |

余额不足、报价过期或已失效的商家费用授权，须由 Core 给出持久拒绝回执。超时、数据库暂不可用或查询不到已接纳记录均保持未知，不能据此释放库存或换 key 再扣款。外部 checkout 不因关页或超时自动取消；当前 Core 接线不提供外部取消、GitStore 退款或提现操作。旧 Store 的历史订单继续按自身的退款与恢复合同处理。

私有 Git 元数据快照上限为 16 MiB。付费订单在请求授权前预留交付、文件元数据、checkout 和结算回执所需的保守空间；后续商品与库存写入必须保留全部未完成订单的预算。无法容纳的订单在付款授权前返回容量错误。具体存储与接口约束由[独立库](https://github.com/LIghtJUNction/gitstore#readme)维护。

## 付款与卖家所得

Core 是唯一资金权威。`balance` 先预留买家全额，Git 持久提交交付后，Core 消费原预留，将净额记入卖家的销售消费余额 `sales_credit`，将手续费记入平台账户。销售收入只能用于站内消费，不能转账，也不能为原充值订单的现金退款提供资金。普通余额原有的转账和充值退款规则继续有效。

Core94 将普通余额与销售收入分别记账。模型、订阅、商店、工具市场和悬赏的合资格消费先使用销售余额，再使用普通余额；预留分别进入 `sales_reserved` 与 `reserved`。取消、未消费部分和消费退款按原资金来源返回，不把销售余额退成普通余额。销售余额不自动偿还普通钱包债务，避免其被用于承接充值退款形成的债务。转账页面只展示并允许使用 `transferable_credits`，总可消费余额仍包含两种来源。

消费支付给其他商家的受限部分继续保持受限。分账时，已使用的销售余额先覆盖手续费的对应部分，剩余部分进入卖家销售余额；买家、卖家或平台共用账户时也遵循同一规则。例如，普通余额支付 200、费率为 500 基点，卖家收到 190 销售余额，平台收到 10 普通余额；卖家随后用其中 10 支付另一笔订单的手续费时，平台收到的这 10 仍为销售余额。费率仅为测试示例。

新增迁移保留既有金额、原始分录及幂等回执，不推测历史混合余额的来源。限制从 Core94 的新记账生效；已有 Core93 销售收入不会被追溯改类。具体分桶、部分退款、历史兼容和核验方法见 [Core 资金指南](core-git-store.md#consumption-only-sales-credit)。

`seller_epay` 使用卖家配置的商户收款。卖家明确授权当前平台费率及单笔上限后，Core 在 checkout 前预留卖家的站内手续费；买家支付的外部本金进入该商户的支付渠道。Core 验证原签名、商户、交易号、支付方式和冻结的实际金额后才允许交付，随后只捕获原手续费预留。外部本金不会再次记为站内钱包充值。

可选支付方式来自 `GetGitStorePaymentMethods`，当前接线提供 `balance` 与符合启用条件的 `seller_epay`。现有站内充值渠道继续为余额充值；新增直接订单支付方式须先完成受信适配与对应验收，页面不接受手填 provider ID 或客户端付款声明。

服务端报价冻结买卖双方、商品版本、数量、整数金额、费率和支付方式；EPay 另冻结商户版本、CNY 金额与换算率。Go 本地 `quote_id` 绑定该报价，Core 保存金融报价引用。商家改价、报价过期或费用授权变化后，新订单需要重新确认。既有订单继续使用原冻结命令。

金融调用按以下顺序执行：

1. Git 保存原订单、有限库存预留和交付容量预算。
2. Core `AuthorizeGitStore` 接纳原授权或返回持久拒绝。
3. Go 保存成功授权回执，再提交该订单的加密交付。
4. Core `CompleteGitStore` 按原支付引用、命令哈希与交付引用完成一次分账。

授权回执丢失时，后台调用 `QueryGitStore` 读取原命令；结算回执丢失时，重复原完成操作。完整金额、商家配置、回调和数据库权限合同见 [Core GitStore 资金指南](core-git-store.md) 与 [RPC 定义](../contracts/proto/lmm/core/v1/git_store.proto)。

## 显式配置与初始化

GitStore 默认不启用。启用前核对独立库版本、原用户身份根密钥、私有数据目录、发货身份、Core 金融策略和独立服务凭据。Core schema 与运行角色权限由 owner 的显式离线安装或升级准备；普通 Core／Go 启动不建库、不执行迁移，也不创建 Git 数据仓库。

从 v0.1.0 发布资产选择对应系统与架构，核对 `SHA256SUMS`，并保留随附的 `LICENSE` 和 `NOTICE`。安装与 LMM 锁定版本一致的 `gitstore` CLI 后，由获授权操作者以目标服务账户创建父目录并初始化。仓库与私钥目标必须尚未存在，下面两条 `install` 仅准备父目录：

```sh
install -d -m 0700 /var/lib/lmm/extensions/gitstore
install -d -m 0700 /etc/lmm.conf.d/secrets/extensions/gitstore
gitstore init \
  --repo /var/lib/lmm/extensions/gitstore/data.git \
  --identity-file /etc/lmm.conf.d/secrets/extensions/gitstore/fulfillment.agekey
```

`init` 创建私有 bare 仓库与独立 `0600` age 身份文件，拒绝覆盖已有路径。Go 启动要求绝对、规范化的路径；私钥及服务 token 必须在数据仓库之外，不能通过目录别名绕过。私密文件仅接受普通 `0400` 或 `0600` 文件。服务进程需要对数据目录的必要写权限，对各自秘密文件的必要读权限。

将 `gitstore` 追加到现有 `host.modules`，保留其他已配置模块，并设置真实的 `host.public_origin`、Web compat 与现有 Core 身份 RPC。下列为合入 `/etc/lmm.conf.d/extensions.toml` 的相关片段：

```toml
[host]
modules = ["gitstore"]
public_origin = "https://api.example.invalid"
web_compat = true

[gitstore]
repository_path = "/var/lib/lmm/extensions/gitstore/data.git"
identity_file = "/etc/lmm.conf.d/secrets/extensions/gitstore/fulfillment.agekey"
core_token_file = "/etc/lmm.conf.d/secrets/extensions/gitstore/core-token"
max_file_bytes = 16777216
```

Core 主配置保留原 `[identity]` 内容并增加独立身份根路径；金融服务显式引用策略文件及专用凭据：

```toml
[identity]
age_master_key_file = "/etc/lmm.conf.d/secrets/core/age-master-key"

[git_store]
config_file = "/etc/lmm.conf.d/core-git-store.toml"
token_file = "/etc/lmm.conf.d/secrets/core/git-store-token"
```

Core 与 Go 的 GitStore 服务凭据是同一专用值的受限配置，与身份传输、旧 Commerce、普通支付及其他模块 token 独立。用户 age 根密钥与商家支付秘密的加密根是两份不同的随机、非全零原始 32 字节文件；发货 identity 则是单独的 age 私钥文本。三者不互相复用。

策略采用 [core-git-store.example.toml](../config/core-git-store.example.toml)，逐项提供 `version`、`platform_account`、`fee_basis_points`、`credential_key_file`、`epay_notify_url` 和 `epay_return_url`。**费率和平台收款账户没有生产默认值；缺少审核后的明确配置，不启用付款。** 测试中的 500 基点只属于测试策略。通知地址应为本部署的 `/api/git-store/payment/epay/notify`，回跳地址可指向 `/store/git`，二者由受信部署配置提供。

Core92 先通过显式离线流程 `core-git-store-v1` 升至固定 Core93，再通过 `core-git-store-sales-credit-v1` 升至 Core94。已有 Core93 安装只执行后一阶段。元数据捕获、明确前驱、升级回执和最小运行权限见 [Core 资金指南](core-git-store.md#exact-schema-capture-and-upgrade) 与[离线升级流程](upgrade-offline.md)。age 公钥派生本身不向数据库回填私钥。停用新购买后仍需保留原订单的查询、已验证回调及合法结算恢复。

升级已有安装前，保留原数据库、私有 Git 数据、密钥与配置的可恢复备份，核对目标版本和所需 schema，再执行对应的显式离线步骤。升级不重跑 `gitstore init`，不替换现有身份材料，也不依赖服务启动修复目录或迁移数据。当前二进制、依赖锁文件、数据库目录指纹和升级回执须能对应到同一组已验证输入。

## HTTP 入口

| 入口 | 用途 |
| --- | --- |
| `/store/git` | 商品、购买确认、兑换、本人订单和商家管理 |
| `/api/gitstore/config` | 文件上限、有限步骤及受信支付方式 |
| `/api/gitstore/products`、`/api/gitstore/files` | 上架、库存与加密文件上传 |
| `/api/gitstore/redeem`、`/api/gitstore/orders` | 兑换、下单与本人订单取货 |
| `/api/gitstore/orders/lookup?kind=order&request_key=…` | 按当前买家的原请求恢复；兑换使用 `kind=redeem` |
| `/api/git-store/merchant/payment` | 当前卖家的支付配置读取与版本化更新 |
| `/api/git-store/payment/epay/notify` | 有界原始 EPay 通知，经 Core 验证后接纳 |

商品与订单 API 要求当前用户认证，写入同时执行来源检查。支付通知以 Core 的供应商证明校验为入口，不能使用普通客户端提交的 receipt 替代。商家配置读取只返回公开参数和 `key_configured`，不返回秘密或掩码片段。

`POST /products` 返回保存后的商品元数据。`GET /products` 与 `GET /products/{id}` 另外提供 `available`，表示当前可交付商品数量，`-1` 表示不限量。验收发布与补货时，使用实际查询结果核对持久商品和库存。

## 验证命令与验收条件

以下命令在固定源码的 sandbox 或云端隔离 runner 执行。工具链读取各项目声明及 CI 固定配置；PostgreSQL 测试使用由 runner 提供的可丢弃 PostgreSQL 18 与 `DATABASE_URL`，不连接生产库。命令列表说明如何验证，实际执行结果在[项目进度](progress.md)绑定源码与回执。

独立 GitStore 仓库根目录：

```sh
go test -race -count=1 ./...
go build -trimpath ./cmd/gitstore
```

LMM 的 `services/extensions` 目录：

```sh
go test -mod=readonly -race -count=1 \
  ./internal/modules/gitstorefunds ./internal/webcompat \
  ./internal/modules/wallet ./internal/composition ./internal/coreclient
```

LMM 的 `services/core` 目录，先准备真实隔离数据库与运行角色 fixture：

```sh
cargo test --locked --lib identity::age_keys::
cargo test --locked --lib config::age_config_tests::
cargo test --locked --lib commerce::git_store::
cargo test --locked --test identity_age_keys --test git_store \
  --test git_store_upgrade -- --nocapture
cargo test --locked --test commerce
cargo test --locked --test payments sales_credit::
cargo test --locked --test financial_profile --test wallet_projection \
  --test admin_profile_independent
```

元数据捕获仅在专用 GitHub-hosted job、回环 PostgreSQL 18 中执行。源码根目录下的命令使用一个尚不存在的输出目录；审阅产出的五种 catalog、manifest 和目标文件补丁后才接纳结果：

```sh
python3 -B scripts/capture-core-git-store-sales-credit-target.py \
  --output "$RUNNER_TEMP/core-git-store-sales-credit-capture" --verify
```

场景还会打开真实资料页，将可见公钥与当前用户接口返回值比较，点击“复制公钥”，再读取浏览器剪贴板验证完整内容一致，并保存桌面和手机截图。接口、页面输入和浏览器存储均检查不含 age 私钥材料；该步骤不代表资料页其他独立模块均已验收。

真实浏览器门禁先由云端 fixture 准备当前 Web 构建、Go 可执行文件、Chromium、私有 RPC socket、各自凭据文件及收据输出路径。在 `services/core` 执行已有精确 gate，并显式启用 GitStore 场景：

```sh
BROWSER_GIT_STORE=true cargo test --locked --lib \
  channel_http::recovery_tests::browser_settlement_test::browser_onboarding_wallet \
  -- --exact --ignored --nocapture
```

| 验收对象 | 必须核对的结果与证据 |
| --- | --- |
| 公钥与托管 | 不同用户公钥隔离、重启稳定、个人资料可复制；停用与匿名领取拒绝；所有公开 DTO 无私钥 |
| 商家完整流程 | 浏览器上传二进制文件，创建文本／文件／唯一库存组合，导入后发布，并可恢复中断的原操作 |
| 一次性兑换 | 同券并发仅一次分配；原请求重放返回原订单；换账号、新 key、过期和撤销被拒绝；缺货不消耗券 |
| 余额购买 | 真实 Core／Go／PostgreSQL 确认原预留，交付后核对买家总额、卖家净额与平台手续费，重复完成不重复记账 |
| 销售收入用途 | 独立核对普通／销售分录与两种预留；销售收入不可转账、不可补充值退款；混合消费、完整及部分退款、释放、共享账户分账均保持来源 |
| 卖家自有支付 | UI 明确授权费率与上限，展示实际 CNY 报价；原签名、金额和商户验证；外部本金不重复入站内钱包 |
| 恢复与容量 | 授权／交付／结算回执丢失、进程重启、确定拒绝及容量逼近时保留原订单、原授权与预留预算 |
| 取货与隔离 | 原买家领取原文本及二进制文件，重复下载内容稳定；跨账号、伪造 recipient、伪造 paid 均拒绝 |
| 发布与运行 | 固定依赖、源码与制品可追溯；主分支工作；二进制进入发布资产；启动不迁移、不生成秘密、不自动初始化 |

EPay 的签名测试夹具验证协议与资金闭环，真实支付商的实收与手续费行为另以其环境和回执验收。记录每次执行的源码、配置、命令、通过／失败／未运行项；组件测试、真实进程、浏览器、发布和生产启用各自留证。
