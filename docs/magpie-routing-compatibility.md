# Magpie 与 New API 的协议和渠道对照

对照基线为 Magpie `b05332d082ae`（MIT）和 New API `04dfcbb71289`（AGPL-3.0）。以下以注册入口和可观察行为为依据。LMM Core 的鉴权、候选选择、计费、请求重放判定仍由各自现有实现负责。

## 模型 API

| 入口 | Magpie 源码行为 | LMM 接入 |
| --- | --- | --- |
| `GET /v1/models`、`GET /v1/models/{id}`、`GET /v1beta/models` | 根据协议和凭据选择模型目录，并过滤可见模型 | 继续使用 Core 模型目录和渠道目录探测。管理界面的草稿探测绑定所选上游和操作者会话 |
| `POST /v1/chat/completions`、`POST /v1/responses`、`POST /v1/messages` | 解析请求，选渠道和供应商协议，原生转发或经统一请求及事件转换 | zconv 定义标准生成路径，Core 拼接已验证的供应商基础 URL。无版本别名属于 Magpie 客户端兼容入口 |
| `POST /v1beta/models/{model}:generateContent`、`:streamGenerateContent`、`:countTokens` | 从末尾冒号分隔模型和操作。前两种进入生成；`countTokens` 是本地估算 | 前两种由 zconv 描述路径、动作和 SSE 查询。Core 保留模型长度、鉴权和请求限制。本地估算属于独立计数功能 |
| `POST /v1/responses/compact`、`GET /v1/responses` | 独立压缩和 WebSocket 生命周期。Magpie 同时注册无版本别名 | Core 已有独立实现，由对应端点管理状态和回执 |
| `POST /v1/messages/count_tokens` | 按可见模型和请求内容估算 | 计数应区分本地估算与供应商真实计数，独立于生成路由 |
| `POST /v1/embeddings`、`/v1/rerank`、`/v1/decisions`、`/v1/systemone`、`/v1/alpha/search` | 分别解析、路由或原样提供资源响应 | zconv 已有 Embeddings、Decisions、System One 资源协议。Core 的向量、重排和工具路径各自保有能力及价格合同 |
| `POST /v1/images/generations`、`/v1/images/edits`、`/v1/audio/transcriptions`、`/v1/audio/translations`、`/v1/audio/speech` | 按能力独立选择渠道，覆盖 JSON、multipart、SSE 和二进制载荷 | zconv 的图像资源协议与 Core 的音频、图像调用按各自合同工作 |
| `GET /v1/realtime`、`POST /v1/videos`、`GET /v1/videos/{id}`、`GET /v1/videos/{id}/content` | 实时会话、异步视频任务与结果下载 | 需要单独的生命周期、鉴权和计价合同 |
| `/api/chat`、`/api/generate`、`/api/tags`、`/api/show`、`/api/version` | Ollama 原生入口 | 独立客户端协议 |
| `/v1/magpie/native/{provider}/{path...}`、Codex 后端、管理和 MCP 路由 | Magpie 宿主的供应商专用通道及运维接口 | 宿主转发、订阅、管理和 MCP 能力归各自应用层 |

入口以 [Magpie 的路由注册](https://github.com/yetone/magpie/blob/b05332d082ae64d1b8143b22a3ef2e8f6f472c0f/internal/gateway/gateway.go#L1173-L1355) 和 [Gemini 动作分派](https://github.com/yetone/magpie/blob/b05332d082ae64d1b8143b22a3ef2e8f6f472c0f/internal/gateway/gateway.go#L2795-L2841) 为准。New API 对照入口见 [Relay 路由](https://github.com/QuantumNous/new-api/blob/04dfcbb7128982d78b63a2ecb15f6d20c7305f44/router/relay-router.go)。其中 Messages 计数端点处于禁用状态。

## 转换和异常

| 行为 | 源码位置 | 采用方式 |
| --- | --- | --- |
| 请求先归一化，再选择供应商投影 | Magpie `ir.go` 及 `gateway.go` 的 `parseRequest`、`buildFor`、`decoderFor`、`makeEncoder` | 复用 zconv 的借用式 IR；工具 ID、上下文、用量和供应商专用字段继续走显式协议规则 |
| Chat 同时带两种推理字段 | Magpie `chat.go::chatDecoder.decode` | zconv 在 OpenAI-compatible profile 中按解码后内容去重，保留不同字段值冲突的明确拒绝。处理缓冲报文和 SSE |
| SSE 携带字符串错误、嵌套错误、Gemini 数字码 | Magpie `upstream.go::carriedError`、`streamErrorText` | zconv 在转换前识别错误并发出终止错误。兼容性错误码来自供应商字段，Core 对外只给稳定错误类型 |
| 已开始流后失败、终态歧义、无完整用量 | Magpie `upstream.go::replyEnds`、`gateway.go::streamFailure`；New API `controller/relay.go::writeRelayStreamError` | 保留 Core 现有输出、重放和结算边界。供应商报告的失败有独立错误码 |
| 超时、限流、故障退避和亲和路由 | Magpie `retry_after_cap.go`、`affinity.go`、`weighted.go`；New API `model/ability.go`、`service/channel.go`、`controller/relay.go` | 保留 Core 已有的逐目标超时、优先级、权重、凭据状态和有界重试；网关的 HTTP 退避和状态证据由 Core 处理 |
| 同协议保留错误形状、跨协议映射 | Magpie `pass_errors.go`、`kept_error.go` | zconv 负责线协议结构，Core 负责过滤供应商原始错误信息。开启供应商字段透传须遵循上游策略和冻结定价 |

关键源码包括 [Magpie 的请求与响应分派](https://github.com/yetone/magpie/blob/b05332d082ae64d1b8143b22a3ef2e8f6f472c0f/internal/gateway/gateway.go#L10707-L11090)、[Magpie 的异常帧解析](https://github.com/yetone/magpie/blob/b05332d082ae64d1b8143b22a3ef2e8f6f472c0f/internal/gateway/upstream.go#L125-L230)、[New API 的 Relay 控制器](https://github.com/QuantumNous/new-api/blob/04dfcbb7128982d78b63a2ecb15f6d20c7305f44/controller/relay.go) 和 [New API 的渠道能力选择](https://github.com/QuantumNous/new-api/blob/04dfcbb7128982d78b63a2ecb15f6d20c7305f44/model/ability.go)。

## 渠道编辑

New API 把供应商、连接参数、密钥、模型及模型映射分开展示；Magpie 也分开管理供应商身份和上游协议能力。LMM 在已有编辑器上共用 Core 的生成路径描述，分别显示实际基础 URL 与请求路径。输入完整操作 URL 时，编辑器可以按当前协议提取基础 URL。

模型目录默认使用已发布的连接设置。编辑基础 URL 或协议后，使用显式输入的临时密钥探测该草稿。探测结果只参与表单内的模型映射；提交渠道配置仍使用已存在的版本比较和确认入口。临时密钥随对话框销毁，保存在草稿之外。相关入口见 [Core 渠道配置](../services/core/src/channel_http/control/configuration.rs)、[渠道编辑器](../apps/web/src/features/channels/components/native-channel-fields.tsx) 和 [目录预览](../apps/web/src/features/channels/components/dialogs/native-channel-catalog-dialog.tsx)。

## Claude Haiku 4.5 的推理设置

当 Claude Haiku 4.5 由 Anthropic 渠道提供时，只有在 Magpie/下游客户端支持原生 Anthropic Messages 的前提下，才应通过该协议发送 Haiku 4.5 支持的手动扩展思考 `thinking: {type: "enabled", budget_tokens: N}`（[Anthropic 模型说明](https://platform.claude.com/docs/en/models/haiku-4-5/overview)）。不要把客户端猜测出的 `high` 预设当成路由能力：通过 OpenAI Chat 或 Responses 请求该渠道时，应关闭推理强度预设（省略 `reasoning_effort` 或 `reasoning.effort`），或改选明确支持所需强度的 OpenAI 路线。`apis` 是可调用入口，不是字段能力声明。LMM 不会自动修改强度、折算思考预算或把严格工具据此降级。
