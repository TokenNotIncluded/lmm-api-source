# 供应商计费与原生用量

本文说明模型配置、输入预留、供应商回执与原生用量查询；末尾保留旧结算策略，不能据此推定当前 Core 已迁移。
当前工作项见[项目进度](progress.md)，历史交付和验收记录见[归档](archive.md)。

## 接口与配置

模型数据面由 Core 负责。主配置的 `[model].config_file` 指向安装方的模型 TOML；
外部供应商使用 HTTPS，`local_http = false`。完整路由结构见[路由指南](../services/core/src/routing/README.md)，
字段以[配置加载器](../services/core/src/config.rs)和[路由配置](../services/core/src/routing/config.rs)为准。

| 操作 | HTTP 入口 | 供应商协议与计价边界 |
| --- | --- | --- |
| DeepSeek 聊天 | `POST /v1/chat/completions` | `openai_chat`；分别计普通输入、缓存读取和输出 |
| Search / Fetch | `POST /v1/tools/search`、`POST /v1/tools/fetch` | `deepseek_search` / `deepseek_fetch`；仅成功请求费，token 单价全为零 |
| Embeddings | `POST /v1/embeddings` | `openai_embeddings`；仅输入 token 价格，输入上界覆盖整个 batch |
| Jina Rerank | `POST /v1/rerank` | `jina_rerank`；仅输入 token 价格，上界覆盖 query 和全部候选文档 |
| Gemini Google Search | `POST /v1beta/models/{model}:generateContent` | `gemini`；token 费加最多一次 grounding 费，`rates.request` 与 `rates.cache_write` 为零 |

Search/Fetch、Embeddings 和 Rerank 使用模型 API Key；生成接口的 OAuth scope
不会自动授予这些入口的调用权。Search/Fetch 不从请求体接受模型、目标或价格。
Search 接受最长 128 字符的 `query`、1–50 的 `count`，以及 `ori_question`、
IP 字符串 `localization` 和布尔 `need_content`；Fetch 接受最长 8192 字符、
有主机且不含账号密码的 HTTP(S) URL，由已配置的供应商抓取。

每条 `external_models` 合同的 `upstream_id/upstream_model/protocol/endpoint`
必须与实际目标一致，输入上界须覆盖整次请求。目标使用 `payload = "adapt"`，
`timeout_ms` 不小于全局 `timeout_seconds × 1000`。供应商密钥放在独立私密文件，
配置中的 `contract_revision`、上下文上界与费率来自安装方审核的供应商合同。

文本生成和 System One 可通过模型配置的 `generation_target_timeout_limit_seconds`
启用目标级总时限。仅 `timeout_ms` 超过全局值的目标会使用更长时限，上限为 240 秒，
且 `lease_seconds` 须比配置上限多 12 秒以上，为最终回执和结算留出时间。
已有 `anthropic_target_timeout_limit_seconds` 配置可继续读取，采用同一生成超时策略。
管理页新增目标时使用 `generation_target_default_timeout_seconds`，缺省使用已配置的
目标上限，再回退到全局时限。目标默认值须介于全局时限与上限之间。
非流式生成在有效总时限内等待响应头。启用较长时限的 HTTP 流式目标也用此时限等待首个响应。
连接和 HTTP 响应体读取空闲分别有独立时限。

### 图片响应格式

模型 TOML 中的 `[[image_providers]]` 按上游 ID 和上游模型配置协议能力。
`response_format = "passthrough"` 是默认值，请求指定的 `url` 或 `b64_json` 会原样发送。
对于固定返回 Base64、拒绝 `response_format` 字段的上游，设置
`response_format = "base64_only"`。生成和编辑请求都会省略该字段，要求 URL 的请求会在发送前被拒绝。
升级使用此类上游的配置时，为相应条目补上 `base64_only`。同一模型的不同上游可以使用各自的设置。

## 钱包初始预扣

在 Core 模型配置文件顶层设置 `wallet_initial_hold_bps`。范围为 1 到 10000，省略时为 10000。500 表示在上游派发前冻结原金额的 5%，向上取整，免费请求仍为零。

同一比例覆盖钱包支付的各模型、分组和 API 入口。原报价、用量上限和额度授权继续用于校验真实费用，订阅配额与密钥预算继续按完整授权上限控制。真实费用超过钱包冻结时，结算事务按已验证的用量从同一钱包可用余额补足，资金不足的请求保留已验证回执和原冻结，待核对后重试。已派发的请求使用派发时记录的初始冻结策略。

## 上游限流与服务暂不可用

站方愿意承担上游可能产生的费用时，可在模型 TOML 顶层设置 `wallet_error_waiver_statuses = [429, 503]`。也可只填其中一个状态码。省略或设为 `[]` 时关闭。重复值和其他状态码会导致配置校验失败。

这项规则适用于使用原生 API Key、由钱包按 token 计费的文本请求。Core 只处理单次派发、收到完整纯错误响应且没有模型输出或用量的请求。本地 SSE 心跳不算模型输出。响应截断、混入工具结果或用量、存在多次派发时，仍按原有证据结算或进入待对账。

命中规则后，Core 在同一事务内记录上游失败、按零费用结清并释放实际冻结额。`final` 事件的 `evidence` 为 `wallet-error-waiver:v1`。原始派发状态和错误响应摘要保留，豁免不会授权重发。供应商合同已明确拒绝受理的请求仍走[原有拒绝处理流程](text-request-and-native-models.md)。

修改配置只影响新请求。历史待对账记录需逐笔核对。站方决定免收费用时，使用数据库所有者配置运行 `lmm-core --config /absolute/core.toml writeoff-model-usage`，通过标准输入传入 `request_ids` 和 `reason`。先预览并核对付款账户、请求范围和实际解冻总额，经确认后再用原参数附上 `confirmation_digest` 提交。

## 统计预扣

已有文本阶梯钱包合同可以配置 `legacy_precharge.statistical_precharge`。
按渠道、模型、分组、当前费率版本和请求档位，以已结算的实测费用计算分位数。
配置包含 `price_version`、`group`、`sample_count`、
`max_request_bytes`、`max_output_tokens` 和 `hold_credits`。
每个档位至少需要 100 笔可比的样本。上线前用后续请求验证覆盖率，费率变动后重新计算。
小额统计预扣适用于档位内的无工具纯文本钱包请求，且不会提高该请求的既有预扣。
最终结算按冻结费率和供应商回执。若可用余额不足，保存回执并等待充值后重试，
钱包不会因统计预扣产生负数。订阅和其他用量合同仍按自己的合同预留。

## 历史成功调用补结

`lmm-core --config /absolute/core.toml reconcile-model-usage` 从标准输入
接收 JSON，必填 `request_ids`、`route_id` 和 `reason`。每批最多 500 个
请求 ID。省略 `confirmation_digest` 时只读预览，返回逐笔冻结费率计算结果、
需补扣金额及多余预留。核对后把同一批参数和预览的 `confirmation_digest`
一起提交，Core 会重新计算并比对摘要。

该入口只接受已进入待核对的旧钱包阶梯文本请求，要求原始派发和上游完成
回执一致，且有实测输入、输出和缓存读取量。缺失缓存写入按零计价，
可计费输出以原冻结上限为限，原始回执完整保留。补扣遵守原授权上限、
预算和可用余额。在任何一笔失败时回滚整批。成功后以相同摘要重放会
返回原结果。该命令在本机运维侧执行。

## 单位与价格冻结

| 字段 | 单位 |
| --- | --- |
| `prices.rules[].rates.input/output/cache_read/cache_write` | 每一百万 token 的 micro-USD；`1000000` 表示 USD 1 / 百万 token |
| `prices.rules[].rates.request` | 每次逻辑请求的 micro-USD；Search/Fetch 按成功请求计数 |
| `external_models[].grounding.usd_micros_per_grounded_request` | 每次 grounded request 的 micro-USD |
| `group_multiplier_ppm`、`speed_multiplier_ppm` | 百万分比；`1000000` 为 1 倍 |
| Core credits | USD 1 = 500000 credits，最终金额向上取整到整数 credit |

Core 在预留前冻结授权分组、路由目标、凭据 revision、供应商合同与价格版本。
结算和恢复使用原报价，后续改价不改变已接收请求的账单。未知回执保留原预留；
客户端断开不会取消账务责任，相同 `Idempotency-Key` 不会重新派发相同逻辑请求。

非流式文本请求已发往上游后，客户端断开时，Core 会在原有总时限、读取时限和响应大小限制内继续读取这一次响应。取得完整有效的用量回执后，按派发时的价格结算，即使客户端未收到内容也可能产生费用。完整的错误响应按已有拒绝和豁免规则处理。超时、响应残缺或缺少必要用量时，保留冻结等待核对。

断开后不会为该请求再发起新的上游调用。派发前断开、流式客户端断开、显式取消和服务排空期限届满时，仍会中止相应工作。

Search/Fetch 使用标量 `billing_mode = "tokens"` 价格结构，但所有 token 单价必须
为零，仅 `rates.request` 可非零；不接受 `tiered_decimal` 或 `upstream_cost`。
例如审核后的单次价格若为 750 micro-USD，在无折扣且倍率均为 1 时计 375 credits；
此数值仅说明单位换算，不是供应商报价。普通文本按次计费另见[专门指南](text-request-and-native-models.md)。

Gemini grounding 需在对应 `[[external_models]]` 内显式配置：

```toml
[external_models.grounding]
mode = "grounded_request_v1"
tool_input = "exclude_search_retrieval_v1"
usd_micros_per_grounded_request = 35000 # 单位示例，须替换为审核后的实际费率
```

这个合同只表达每次请求的 0/1 grounding 费，不能表示按搜索 query 数收费的合同。
调用使用 `tools: [{"googleSearch": {}}]`，不与函数声明等工具混用。
流式入口为 `:streamGenerateContent?alt=sse`，采用相同的价格冻结和计数规则。

## 输入预留与精确计数

原生 Responses compact 与加密上下文重放见[压缩上下文](responses-compaction.md)。
它们使用显式审核的完整上下文上界，不属于下述纯文本精确计数 profile。

`external_models[].reservation` 是[严格 tagged union](../services/core/src/model_http/provider_policy.rs)。省略或 `mode = "context_max"` 使用审核后的完整输入上界，不请求计数器；未知 mode/字段、缺失或为零的 exact timeout 均为配置错误。

`openai_responses_exact_v1` 只接受显式审核的官方 `https://api.openai.com/v1` 基址、`openai_responses` 协议和固定日期模型。日期后缀仅排除 alias，不证明模型存在或供应商计数语义正确。以下仅示范字段，限额和 revision 必须按实际合同替换；原记录中的真实供应商验收仍为 **NOT_RUN**。

```toml
[[external_models]]
upstream_id = 1
upstream_model = "gpt-4.1-2025-04-14"
protocol = "openai_responses"
endpoint = "https://api.openai.com/v1"
max_input_tokens = 1048576
max_output_tokens = 32768
contract_revision = "replace-with-reviewed-contract-revision"

[external_models.reservation]
mode = "openai_responses_exact_v1"
count_timeout_ms = 2000
```

该 profile 仅支持无状态、非流式纯文本。最终编码体必须含 `model/input/store:false/stream:false` 及正的 `max_output_tokens`；可选 instructions 为字符串。input 可为字符串或完整的 system/developer/user/assistant 消息，文本块用 input_text，assistant 也可用 output_text。计数投影保留全部消息和 instructions。tools、历史 item 引用、conversation ID、媒体、schema、cache controls 及未审核 sampling/reasoning 字段均拒绝；准入应在编码器可能丢字段前完成，不通过删字段、换路由或降级 profile 接受请求。

路由和编码冻结后，[计数实现](../services/core/src/relay/input_count.rs)把完整 model/input/instructions 投影发到固定 `https://api.openai.com/v1/responses/input_tokens`，与生成使用同一凭据和 ProviderTransport。DNS/TLS、origin/peer 固定、禁代理/重定向以及 connect/header/read/body 限额一致；gate 总 deadline/cancellation 与专用 count timeout 共同覆盖交换。连接准备前后都检查 route availability，撤销后不能继续计数。

响应只接受 `object = "response.input_tokens"` 和不超过原模型输入上界的无符号整数。不估算、不截断、不换路由重试、不回落 context-max；失败发生在预留前，不产生 usage/start 派发许可。观察记录仅保存计数、输出 cap、投影版本及冻结生成体/计数请求/响应的 SHA-256，不含正文、instructions、API Key 或 Authorization。它是准入证据，不是 usage 或结算回执；生成必须发送同一份保留字节，金融合同准备前再次核对路由与编码体。

### 准入与恢复

派发前，[冻结合同](../services/core/src/billing/charging/contract.rs)将 `reservation-contract:v1` 与 `reservation-admission:v1` 在请求、预算检查和钱包预扣的同一 SERIALIZABLE 事务内保存，固定 route、凭据引用/revision、wire digest、输入/输出上界、缓存含义与价格。两者都不能带可结算 usage，audit-only provider observation 也不能代替终态。

配对证据缺失、格式错误或不匹配会阻止派发/结算，恢复保留原预扣，不为旧 UNKNOWN 补证、释放或记零。旧负债与另行补偿分开；恢复使用存储合同，预留 COMMIT 确认丢失用原 request ID 核实，派发确认丢失不授权第二次发送。

[System One](text-request-and-native-models.md#system-one) 使用独立 `systemone_native_v1`：保留完整输入上界和输入单价，绑定有界 JSON/multipart 字节，output 仅为不计价元数据，不声明生成输出上界或调用 Responses counter；通用恢复仍检查原配对证据。

该合同使用既有事件存储，不单独引入 schema migration；旧 recovery worker 必须理解合同版本和语义才能处理新请求，不能据此承诺二进制回滚兼容。[默认 Billing::reserve_prepared](../services/core/src/relay/types.rs) 只接受无 count observation 的 context-max；exact route 必须显式实现 prepared adapter，不能静默调用旧 reserve。

定向 parser/adapter 检查如下。本地 counter fixture 只验证代码，不证明官方供应商、生产配置或部署验收。

```sh
mise exec -- cargo test --manifest-path services/core/Cargo.toml --lib input_count
```

## 回执与计费依据

**缓存和推理用量保留供应商明确计数。** DeepSeek 的 `prompt_cache_hit_tokens`
映射为缓存读；与 `prompt_tokens_details.cached_tokens` 同时出现时必须一致。
若 hit、miss 和总输入同时存在，须满足 `hit + miss = prompt_tokens`。
缺失缓存计数保持未知，只有合同显式配置 `missing_cached_tokens_is_zero` 或
`missing_cache_creation_tokens_is_zero` 才采用对应的缺失即零规则。
`reasoning_tokens` 是输出总量的子集，不重复相加。Chat 的 `reasoning_effort` 和
Responses 的 `reasoning.effort` 接受 `none/minimal/low/medium/high/xhigh/max`，
按原值转发；端点是否接受该档位仍由选中的供应商合同决定。

**Search/Fetch 根据完整回执确定成功次数。** Search 的 HTTP 200 JSON 必须有
`results` 对象数组，非空计 1、空数组计 0；Fetch 必须有字符串 `content`，
去空白后非空计 1、否则计 0。通过传输校验的完整 4xx/5xx 回执计 0，操作结果为
`failed`；空结果的 HTTP 200 为 `completed`。缺失字段、错误结构、超时或不完整
响应保持待核对，恢复读取原 HTTP 状态、计数与摘要，不把未知结果当成免费成功。

**Grounding 计数与检索 token 分开保留。** 非空 `webSearchQueries` 或带有效 URI
的 web grounding chunk 建立发生 grounding 的证据；多块流只累计同一请求的 0/1 状态。
明确空 query 且无 web grounding 可证明 0，完全缺失证据仍为未知。
`usageMetadata.toolUsePromptTokenCount` 保留为 `tool_input_tokens`；上述合同不将
其再加入可计费输入。Grounding 与 token 费用合并后应用冻结倍率和折扣，只做一次 credit 取整。

**Embeddings/Rerank 要求完整输入用量。** Embeddings 接受字符串、字符串数组、
token ID 数组及其批量形式，最多 2048 项，支持 `float/base64` 与可选 `dimensions`。
响应必须覆盖全部索引、维度一致且数值有限，`usage.prompt_tokens == usage.total_tokens`。
Rerank 接受非空 `query`、最多 2048 个字符串 `documents` 和合法的
`top_n/return_documents`；使用 `usage.total_tokens`，同时出现的 `prompt_tokens`
须一致。两者输出计费用量固定为 0，不按向量维度或结果数量推算 token。

实现入口：[缓存解码](../services/core/src/relay/decode.rs)、[工具价格与回执](../services/core/src/billing/tool_price.rs)、
[grounding 合同](../services/core/src/billing/grounding_price.rs)、[输入型模型校验](../services/core/src/model_http/input_contract.rs)。

## 原生用量与导出

| 身份与用途 | GET 入口 |
| --- | --- |
| 管理员列表、汇总 | `/core/v1/usage/admin/logs`、`/core/v1/usage/admin/stats` |
| 管理员／个人 CSV | `/core/v1/usage/admin/export.csv`、`/core/v1/usage/self/export.csv` |
| 个人列表、汇总 | `/api/log/self`、`/api/log/self/stat` |
| 管理员／个人看板 | `/api/data`、`/api/data/self` |

这些入口使用 Web 会话；管理员入口另查管理权限。个人范围按操作者与个人密钥
所属账户限定，团队出资的个人密钥记录仍在个人范围，团队所属密钥不因此暴露。
历史日志与原生用量是不同来源，页面切换来源后使用对应查询和导出接口。

共同筛选为 `start_timestamp/end_timestamp`（Unix 秒）、`model_name`、`token_name`、
`group`、`request_id`；管理员可加 `username`。时间窗最多 31 天，缺省最近 31 天。
列表使用 `p/page_size`，每页最多 100；CSV 不接受分页参数，读取同一授权快照中的
完整匹配结果，输出最多 32 MiB。非零 `channel` 和非空 `upstream_request_id` 被拒绝。
超限、超时或证据损坏明确报错，不产生静默截断的成功文件。

账单区分预留、已结算、退款和净消费；未结算记录的最终用量与消费留空。
请求错误与计费待核对独立判定。上游明确返回 HTTP 4xx 或 5xx 时，
尚未结算的请求同时出现在失败和待核对筛选中，预留金额仍按原记录展示。
工具日志的 `tool_requests` 与 CSV 的 `successful_tool_requests` 表示同一 0/1 计数，
`outcome/provider_http_status` 区分操作结果与账务状态。Grounding 单列
`grounded_requests/tool_input_tokens`。缓存统计保留读、写与 5m/1h/12h 写入分项；
缺少完整证据为 `null`，显示 `—`，不能用零补齐。CSV 采用字段白名单并处理公式前缀，
不包含供应商原始响应、凭据或任意诊断对象。

查询与导出合同见[用量实现](../services/core/src/usage.rs)和[CSV 编码](../services/core/src/usage/export.rs)；
相关回归见[用量测试](../services/core/src/usage/index_tests.rs)、[输入接口测试](../services/core/src/model_http/input_api_tests.rs)
及[工具接口测试](../services/core/src/model_http/tool_api_tests.rs)。测试源码仅说明检查入口，执行结果以对应冻结记录为准。

## 历史结算策略

以下保留旧 Go 单体及当时 Rust 实现的政策和回归范围。当前 Core 的[供应商回执校验](../services/core/src/model_http/provider_policy.rs)与[结算接口](../services/core/src/relay/types.rs)要求原合同下的完整用量；缺失证据进入待核对，不能把历史估算或前端遗留设置直接当作新合同。

### Responses 历史缺失用量

旧实现将 text、refusal、function arguments、reasoning text/summary 的 delta 计为本地输出下界；仅在没有任何 delta 文本时，成功 `response.completed/response.done` 的终态 snapshot 才提供文本、拒绝、字符串函数参数及可见 reasoning。排除加密 reasoning、图片和工具 metadata，不改供应商原响应，也不猜补部分已观察 item 之外的其他 snapshot item。

已接受的供应商 usage 优先。生命周期零占位不能覆盖先前用量或压掉后来输出；终态明确零则抑制本地输出、历史/预扣 fallback，零与缺失必须分开。独立定价的实际工具调用仍按原规则。

| 历史证据 | 当时结算策略 |
| --- | --- |
| 无事件；created-only 后 EOF；无 usage/输出的 incomplete、cancelled、failed 或 flat error | 不估算消费，受理本身不证明输入已消费 |
| 无 usage 的成功终态生成内容，或已观察到可计费 delta | 使用输出下界和有界请求侧输入估算 |
| 实际输出后 EOF、读失败、客户端取消或 failed/error | 保留原部分结算与禁止重放行为 |
| 供应商终态明确零 | token 零费，不用历史/预扣 fallback |

输入估算上限为 1,050,000 tokens；成功、缺失 usage 且无可计数输出仍使用当时的 successful-empty fallback。flat error 立即结束，后续 completion 不覆盖失败，也不再发第二个 synthetic interruption；表面 completed 但带非 null error 不能产生终态输出估算。

[#373](https://github.com/TokenNotIncluded/lmm-api/issues/373) 曾要求显式失败且无 usage 时零 fallback，同时要求 [#341](https://github.com/TokenNotIncluded/lmm-api/pull/341) 的 `failed_text` 保持收费，两者冲突。维护者于 **2026-10-03** 明确选择保留已输出内容的部分计费；无输出失败、created-only、空 incomplete 继续为零。这是历史政策决定，不是本次新增结算规则。

原 Go HTTP/gzip 测试比较 wallet、Token、用户用量、消费日志 quota 和一次上游调用；覆盖拒绝中断、终态各类输出、snapshot 去重、明确零、completed-with-error、flat error，另有非流式零用量。历史 WebSocket 的 58 个上下游/SQL 用例还覆盖占位、五类 delta、失败部分输出、nested error、重放、新尝试和输入估算；下游成功槽与 token 结算独立。当时 Rust 有对应单测和显式 ignored 的 PostgreSQL HTTP 结算套件；普通测试通过不等于隔离 PG 套件运行通过，这些数量不是当前分支验收结果。

### Claude 历史无输出拒绝

旧 Go 的 **系统设置 → 模型 → Claude → Do Not Charge for Claude Refusals Without Output** 保存 `claude.refusal_no_output_no_charge_enabled`，默认/缺失均为 false。只应在所有选中供应商都遵守无输出拒绝免费合同时启用；它不改变第三方账单，混合或未审核供应商保持关闭。

豁免要求明确 Claude refusal、没有任何输出 content block、供应商明确报告 output tokens 为零；流式必须以最终 message_delta 为证，message_start 零占位不够。缺失 usage、单纯空响应、已有输出后的 refusal 均不满足；即使空 text/tool block 也阻止豁免。非空 `usage.iterations` 表示此前 fallback 可能收费，继续正常结算；畸形 category 保守处理。

按原文 2026-09 的[Anthropic 拒绝计费规则](https://platform.claude.com/docs/en/build-with-claude/refusals-and-fallback#how-refusals-are-billed)，`stop_details.category` 为 `bio/frontier_llm/reasoning_extraction` 的零输出拒绝仍收费，其他及 null/缺失 category 才可能豁免。这是历史核对时间，不证明供应商规则至今不变。

符合条件时退还 wallet、subscription、API-key quota 的全部预付，跳过倍率、固定价、tiered expression 与工具附加费；请求数增加，quota/token 消费汇总为零。消费日志保留真实 input/cache 诊断计数并标记 `billing_exempt_reason=claude_refusal_no_output`，refusal debug reason 仅在管理员 metadata，客户端 usage 原样。原 native Messages、转 Chat/Responses 共用证据校验；当时 Claude adaptor 接通已有 Responses 转换器，身份、组倍率、价格锁、`/fast`、OAuth 模式或 admin AI 状态都不是豁免依据。

## 官方模型价格目录

价格目录使用 `index.toml` 和 `models/`。索引的 `[models]` 将完整模型 ID
映射到独立的 TOML 文件。模型文件只保存官方来源、单位、费率和可选的阶梯费率。
模型基准价为 1×。分组倍率和速度倍率在发布配置中单独维护，未指定的分组倍率默认 1×。

```toml
version = 1

[models]
"provider/model" = "models/provider-model.toml"
```

用管理员权限获取一次 `GET /core/v1/admin/routing/configuration` 的返回值。
下面两个命令在本地运行，不修改服务器。导出目标须为尚不存在的目录。

```sh
python3 scripts/model-price-catalog.py export routing.json model-prices
python3 scripts/model-price-catalog.py preview routing.json model-prices/index.toml > preview.json
```

默认按完整模型 ID 合并，保留未列出的基准价和分组倍率。只有明确要以完整目录
替换全部基准价时才传 `--replace`。空目录和与跟随规则冲突的条目会被拒绝。
仓库内的 `config/model-prices/index.toml` 是增量目录。2026-12-17 核对了
[OpenAI 标准价](https://developers.openai.com/api/docs/models/gpt-6.3-astra)
和 [OpenRouter 模型报价](https://openrouter.ai/api/v1/models)。GPT-6.3 Astra
的 272,000 输入 token 分界包含缓存读取，超出后整次请求用长上下文价格。
OpenRouter 的条目只覆盖文本，未包含图片、音频和搜索费用。单独确认供应商的
计费范围、分组倍率、充值折扣和手续费后再开放路由。

管理员可在渠道的模型接入弹窗单独开启每小时同步。后台使用渠道已有的目录接口，
每 30 秒最多查询一个到期渠道，按两台节点共享的数据库时间和互斥锁调度。
自动同步只保存模型列表并保留待定项。空返回和失败保留原目录，未发现变化时
不发布新版本。更换地址、协议或当前凭据后需重新开启。价格和启用路由仍需单独发布。

维护模型时同时更新索引和该模型的文件。提交 `preview.json` 到
`POST /core/v1/admin/routing/configuration/preview`，核对生成的路由和价格版本，
确认后带回预览返回的 `confirmation_digest`，通过同一配置资源的 `PUT`
发布。每次修改前重新获取当前配置，保留并发版本检查。Core 保存发布快照用于运行和
账单审计，历史请求继续按原冻结价格结算。目录只存经过确认的官方价格，
缺失的价格通过未定价模型页处理。

## 价格与账本的只读核查

在独立的命令行中设置只读数据库连接，先执行 `set -o pipefail`。
下面的查询只输出汇总。不要把中间数据流重定向到日志或提交到仓库。

```sh
set -o pipefail
psql -X -v ON_ERROR_STOP=1 -f scripts/audit_native_billing.sql
python3 scripts/replay_model_receipts.py --sql |
  psql -XqAt -v ON_ERROR_STOP=1 |
  python3 scripts/replay_model_receipts.py
```

第一条检查支付凭证、冻结汇率与折扣、原充值流水、累计退款、借贷平衡、余额、
请求预留和渠道统计。虚拟币、订阅及历史迁移要按各自账本单独核对。
未到账、退款凭证冲突、冻结待核对和渠道统计缺口是不同状态。
不要用渠道汇总修改钱包。SystemOne 的渠道归属要求唯一的原始合约、发送记录、
同一路由的完整回执和匹配的计量上限。旧汇总需在维护窗口执行已有的渠道统计重建流程。

第二条仅复算已完成的文本请求，用请求冻结的计价分支、实际用量与两级倍率，
最后一次性四舍五入。它不重选时段，也不检查外部采购发票。
缺回执、重复回执、用量冲突、未知计费维度、空结果和任一单笔不符都返回非零。
退款按累计金额计算应冲回的额度，再扣除已冲回部分。拆分退款不能改变总额。

### 计费底价与充值手续费

`check_model_costs.py` 读取已发布配置或隔离库发布后回读的配置。
供应商目录与模型基准价使用相同 TOML 格式，但必须按实际采购合同填写。
逐个渠道传入目录，按上游模型 ID 匹配，检查两边的所有输入长度分界点。
`--retained-ppm` 是扣除充值折扣、收款费用和换汇后，每百万面值实收的份数。
`--cost-ppm` 是含采购手续费的每百万报价实际成本。
该检查限于已提供的文本费率，不覆盖搜索、工具、图片、存储、税费、额外服务费、
按请求舍入造成的差额或未回传的用量。缺失采购成本、缺售价、低于成本或不支持的计量
都会返回非零。禁止将公开零售价当作渠道的私有采购折扣。

```sh
python3 scripts/check_model_costs.py routing.json supplier/index.toml \
  --channel 53 --retained-ppm 860000 --cost-ppm 1055000
python3 scripts/check_topup_margin.py "$PAYMENT_CONFIG" \
  --cny-per-usd 6.7087 --multiplier 1.2 --processor-pct 3.9 --fixed-usd 0.50 \
  --purchase-usd 100 --purchase-pct 5.5 --purchase-min-usd 0.80
```

第二条只读本地支付配置。按最低面值和各个精确折扣档位试算，不读密钥文件。
`--coupon-pct` 可以模拟叠加优惠，默认 0。假定所有额度均按所给倍率消费。
输出包含实收、保本倍率和消费后的估计结余。没有正实收时保本倍率为空。
参数为 2026-12-17 的公开费率场景，实际输入请用各自商户清算单和采购发票。
参考 [Waffo Pancake](https://www.waffo.ai/pricing)、
[OpenRouter](https://openrouter.ai/docs/faq) 和
[国家外汇管理局](https://www.safe.gov.cn/AppStructured/hlw/RMBQuery.do)。

`model-price-catalog.py preview` 可重复指定 `--adopt-flat MODEL`，
将全站相同的现有固定文本费率加入目录，来源标为站内价。
任何不一致的分组倍率、分档、计次、舍入规则或既有跟随项都需单独核对。
[Claude Fable 5.2](https://platform.claude.com/docs/en/models/fable-5-2/whats-new-fable-5-2)
的 5 分钟和 1 小时写入分别定价。不要把一种缓存时长的价格套用到另一种时长。
