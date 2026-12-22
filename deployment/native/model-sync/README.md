# 模型目录自动更新

在共用 PostgreSQL 的站点只给一台主机安装定时器。每十分钟检查，随机延后最多 30 秒。管理员页面原有的自动发现开关仍单独工作。此任务按主机策略选择可自动发布的渠道，不需要保存管理员登录信息。

## 能力同步

先更新两台 Core，再安装脚本和定时器。Chat 的用户消息可传入 video_url.url（HTTPS 或内联视频），Gemini 的 inlineData 支持 MP4、WebM、QuickTime 和 MPEG。跨协议转到 Gemini 只支持内联视频。现有请求大小限制和计费校验继续生效。

OpenRouter 的模型清单和活跃标准端点决定可用能力。仅更新自动生成且所有权指纹一致的渠道上下文中的输入类型、推理和工具调用，保留上下文额度和手工配置。原生 GPT 和 Claude 不通过该目录声明视频。独立计价的非零视频费用需复核。目录只声明协议能力，不意味着所有账号或供应商已开通。

每轮复用公开目录响应，对所有型号比较 ID、输入输出类型、参数和接口，覆盖暂停渠道之外的公开变化。state.json 保留 public_features 和最近一次变化 last_public_change。首次读取只建立基线，数量低于上次的 70% 时保留原快照。last.json 的 community_catalog_matches 为空表示未取得参考数据。公开目录变更不会启用或删除渠道。

每轮报价把活跃标准端点声明的原生工具名称并集、参数和输入输出类型记入 state.json 的 observed_features。last.json 的 feature_changes 显示本轮新增和移除项，首次观察按新增记录。观察记录包括待审报价，不会自行开通收费工具。

每轮报价使用固定公开地址 [models.dev](https://github.com/anomalyco/models.dev) 的 api.json，按 openrouter 的精确 ID 交叉核对。last.json 中 community_matches 为匹配数，capability_drift 列出差异。零匹配也可能是参考源不可用。参考源不接收本站模型清单，无法修改任何费率或路由。上游公布延时、轮转限额、暂停和预检都会影响生效时间。

## 参考价与实际计费

开启 `sync_inventory_prices` 后，若本轮没有待发布的路由和实际费率变更，且没有待审报价，则单独核对已发现的未路由模型，每轮最多 256 项。只更新本任务管理且指纹相符的参考价。手工报价、已绑定路由、跟随价和已计费的规则不在此范围内。参考价不开放调用。检查 `last.json` 中的 `reference_candidates` 和 `held`，原始渠道费率保存在本机 `reference.json`。

参考价按精确型号取值，分时文本费率记录上界。已退役的四个 Claude 日期版本标注历史来源。媒体与工具费用以各项单独报价为准。动态路由的额度按上游实际成本核算，不能把 -1 当成免费。两台 Core 都支持 Auto Code 后才可开启 `allow_auto_code_cost`。两台 Core 都支持保留既有通用写入计量时，才可用 `document_legacy_prices` 将原生模型的既有费率补入价目表。

## 选择范围

- 首次初始化冻结当前目录、现有路由和待审名单。之后只处理新增 ID。即使管理页面先刷新了上游目录，任务也能找到新 ID。不会删除旧模型、重开停用路由或覆盖人工调价。
- 只读取 Core 原配置中已绑定到同一渠道和同一 HTTPS 地址的凭据。禁用代理与重定向。只请求模型和报价接口，不发送推理请求。
- `paid` 和 `free` 以 OpenRouter 的精确 ID、活跃标准端点和文本费率为准。`:free` 必须所有可计量费用均为零。还原促销折扣，逐项取多供应商、分时价格的上界，保留输入长度阶梯。拒绝按请求计价、未知费用、非文本输出和缺失报价。没有单列的缓存写入时长采用 Core 的统一文本写入价。文本价格核对不覆盖原生工具、搜索、媒体或未公开的采购价。
- 启用 `sync_official_prices` 后，任务使用独立无凭据进程，从 OpenAI、Anthropic、Google、Grok、DeepSeek、Kimi、MiniMax、Z.ai 和阿里云读取官方美元文本价格。先读取当前生效的标准价，发布前再读一次。两个读数不一致、币种或表格不明、分档不兼容时保留原价。渠道列表暂时不可用时，已接管的官方基准价仍可独立核对。
- 首次启用会记录可识别的站内原生模型及其完整价格指纹。后续人工修改、待审价、价格跟随关系、分组缺少相应档位都会阻止覆盖。只有站内已有计费接口能表达的费率会自动更新。保留所有分组倍率和停用状态。未匹配的模型只保留当前价格。调整官方开关不会复位历史指纹。
- 对于新发现的原生 GPT 和 Claude 模型，仍需可用的渠道与能力数据。启用官方同步后只接受厂商标准价，按原有协议区分长上下文、GPT 的 30 分钟和 12 小时缓存、Claude 的 5 分钟和 1 小时缓存。外部报价无法证明折扣渠道的采购成本。带供应商前缀的 OpenRouter ID 使用渠道报价。对有两种缓存写入时长的 `openai/gpt-*`，采用 OpenAI 官方分档，并检查每档每个计量项能否覆盖渠道标准价。覆盖不足时保留原价并记入待复核列表。
- 以 UTC 日期选择 Google 公布的分段生效日，仅在官方明确标明旧端点自动转向时跟随指定替代型号的价格。DeepSeek 依照 UTC 峰谷时段和中国节假日计价，已核对 2027 年假日。分时制度变化或未核对的新年度需要更新日历。Kimi K3 旧计量协议没有分别报告两种写入时长，不改变其计量方式。
- 渠道报价只跟踪自动上架的模型和初始化选择 `adopt_matching_feed_prices` 时逐项匹配的既有单渠道目录价。单次价格跌至原价一半以下或涨至两倍以上时暂缓，代码中有单独核实的 Gemini 3.5 Flash 迁移例外。异常记入 `held`，下次重新核对。遇到已下架、无法访问或突然收费的免费模型时，保留路由供人工复核。
- OpenRouter 每轮最多查询 `max_quotes` 个不同报价，按游标轮转。每次最多发布 `max_changes` 项可调用模型变更。用 `paused_channels` 暂停指定渠道，用 `exclude_models` 排除精确站内 ID。渠道、来源、模板或倍率调整后需要核对策略指纹。不要删除历史状态来重置规则。

## 运行和恢复

要求系统提供 Python 3.11+、systemd、原生 Core 和 PostgreSQL 工具。单次任务用服务账户读取上游，用本地 PostgreSQL 账户在 Core 所有者角色下执行受限的版本发布。判断有变化后，才在临时目录初始化独立数据库。隔离库使用临时凭据和模拟供应商密钥，运行生产同一份 Core 二进制，验证预览摘要、价格编译、登录态价格投影、回滚以及重放。生产通过原生发布函数在同一事务内比较完整快照、继承渠道健康状态并回读，版本冲突即放弃。无变化时不发布。

将本目录的 `sync.py`、`catalog.py`、`inventory.py`、`provider.py`、`vendor_sources.py`、`vendor_prices.py`、`preflight.py`、`release.py` 与源码同一版本的 `scripts/check_model_costs.py` 和 `scripts/model-price-catalog.py` 安装在 `/usr/local/lib/lmm-model-sync`，目录及代码归 root 所有。将 `deployment/postgres/grant-core-runtime.sql` 以 `grants.sql` 为名放在同一目录，保留同目录的 `verify-channel-observations-owner.sql`。这两个文件只在隔离库执行。将两个 systemd 单元放在 `/etc/systemd/system/`。

在仅 root 可读的 `/etc/lmm-model-sync/` 中保存 `site.toml` 和根据样例替换的 `policy.toml`。站点文件使用以下字段。

```toml
database = "example_core"
core_config = "/etc/lmm/core.toml"
core = "/usr/local/bin/lmm-core"
service = "lmm-core.service"
port = 3101
state = "/var/lib/lmm-model-sync"
```

在本目录执行 `python3 -B -m unittest discover`。部署时先确认服务已就绪、二进制与正在运行的实例一致、模板路由的协议与分组正确。初装只初始化一次。

```sh
systemctl daemon-reload
set -- /usr/local/lib/lmm-model-sync/sync.py --site /etc/lmm-model-sync/site.toml --policy /etc/lmm-model-sync/policy.toml
python3 -EBs "$@" --initialize
python3 -EBs "$@" --check
systemctl start lmm-model-sync.service
systemctl enable --now lmm-model-sync.timer
systemctl list-timers lmm-model-sync.timer
journalctl -u lmm-model-sync.service -n 20
```

`last.json` 记录最近一次结果。查看 `official.verified`、`official.models`、`official.unavailable` 与 `official.partial` 可核实来源、匹配数、不可用来源和未覆盖的计量项。`state.json` 保存历史 ID 和托管指纹。保留最近 12 份变更前快照。不要把状态目录提交到仓库。需要停止时执行 `systemctl disable --now lmm-model-sync.timer`，等正在执行的单次任务结束。确认当前版本和最新发布摘要与快照匹配后，用同一组参数执行 `python3 -EBs "$@" --rollback 当前路由版本号`。回退会生成新版本，保留其间已发生的交易记录。
