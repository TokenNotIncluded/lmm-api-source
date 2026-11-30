# 在应用中接入 LMM 登录

## 已开放的原生客户端

当前 Core 按部署配置开放预登记客户端。查询实例的
`/.well-known/oauth-authorization-server`，从 `lmm_client_ids_supported`
读取该实例可用的内置客户端。使用第三方注册功能时，客户端由应用所有者管理。

| 应用 | Client ID |
| --- | --- |
| LMM CLI | `lmm` |
| OpenCode | `lmm-opencode` |
| Pi | `lmm-pi` |
| VS Code | `lmm-vscode` |
| Magpie | `lmm-magpie` |
| DSH | `lmm-dsh` |
| CodeWhale | `lmm-codewhale` |
| Zed | `lmm-zed` |
| CC Switch | `lmm-cc-switch` |

模型额度配置见[原生客户端与有限额度](oauth-client-metadata.md#原生客户端与有限额度)。
Magpie 和 CC Switch 有额外的安装绑定与刷新参数，分别见
[Magpie 合同](magpie-backend.md)及[核心身份](core-identity.md#客户端-oauth2-授权)。

## 原生公共客户端授权码流程

1. 固定实例的 HTTPS issuer 并获取发现文档。使用系统浏览器。
   先将回调服务器绑定至 `127.0.0.1` 的可用端口，使用
   `http://127.0.0.1:<端口>/oauth/lmm/callback` 作为 `redirect_uri`。
2. 每次登录生成独立的随机 `state` 与 PKCE `code_verifier`。计算
   `BASE64URL(SHA256(code_verifier))`，不加 padding。打开文档中的
   `authorization_endpoint`，以查询参数发送以下字段。

   | 字段 | 值 |
   | --- | --- |
   | `response_type` | `code` |
   | `client_id` | 应用自己的 Client ID |
   | `redirect_uri` | 本次回调地址 |
   | `resource` | 实例 issuer 加 `/api/oauth2` |
   | `scope` | CLI 用 `catalog:read balance:read`；模型客户端用 `catalog:read balance:read usage:read models:invoke` |
   | `state` | 本次独立随机值 |
   | `code_challenge` | PKCE 摘要 |
   | `code_challenge_method` | `S256` |

3. 在回调核对 `state` 和 `iss`，处理用户拒绝，再取出一次性
   `code`。对 `token_endpoint` 使用 `application/x-www-form-urlencoded`
   POST，发送 `grant_type=authorization_code`、`client_id`、`resource`、
   `code`、原 `redirect_uri` 和 `code_verifier`。
4. 把访问令牌和刷新令牌保存在系统凭据库。仅向配置的 issuer 发送 Bearer
   访问令牌，模型目录使用 `GET /api/oauth2/catalog`。模型调用按目录中的协议
   和 group 发送。用户授权的预算覆盖同一个授权族刷新前后的调用。
5. 刷新使用 `grant_type=refresh_token`、`client_id`、`resource` 和
   `refresh_token`。同一授权族串行刷新并原子保存新令牌。
   普通客户端收到无法确认的刷新结果时应重新授权，旧 refresh 重放会撤销授权族。
   断开连接时向 `revocation_endpoint` POST `client_id` 和 `token`。

授权码、verifier 和令牌都应从日志中移除。对 `invalid_request` 检查回调及参数，
对 `invalid_grant` 重新授权，对 `invalid_scope` 核对实例配置及已同意范围，
对 `temporarily_unavailable` 保留错误并按端点语义恢复。

原生回调、PKCE 和重定向校验规范见
[RFC 8252](https://www.rfc-editor.org/rfc/rfc8252.html)和
[RFC 9700](https://www.rfc-editor.org/rfc/rfc9700.html)。

## 第三方应用登录

在支持 OAuth 客户端注册的实例进入个人设置的 OAuth 客户端卡片，输入应用名称、
选择 Web 或原生应用，并填写回调地址。管理员可在同一页面登记平台应用。
每个应用保留自己的 Client ID。

Web 回调使用完整 HTTPS URL。原生回调登记 `http://127.0.0.1/callback`
或 `http://[::1]/callback` 一类模板，发起授权时带上真实监听端口。
同一个回调只有原生 loopback 的端口可以变化。应用应先启动回调监听，再打开系统浏览器。

在 OAuth 授权流程中选择自己的 Client ID，并将 `scope` 设为 `openid`。
同时发送每次登录独立的随机 `nonce`。令牌交换使用服务端返回的发现端点、
PKCE verifier 及授权时原样保存的回调地址。验证 ID Token 的签名、`iss`、
`aud`、`exp` 和 `nonce`，应用用户主键取 `iss` 与 `sub`。
如读取 UserInfo，需要核对其 `sub` 和已验证的 ID Token 一致。
刷新时省略 scope 或传 `openid`，停用应用后应清除本地令牌并提示用户。
模型访问继续使用单独的模型授权和用户同意。
[OpenID Connect Core](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation)。

### 管理接口

使用当前浏览器会话的 Bearer access token。请求正文为 JSON。

| 操作 | 个人 | 平台 |
| --- | --- | --- |
| 列表和创建 | `GET/POST /core/v1/oauth-clients` | `GET/POST /core/v1/admin/oauth-clients` |
| 停用 | `DELETE /core/v1/oauth-clients/{client_id}` | `DELETE /core/v1/admin/oauth-clients/{client_id}` |

创建正文为 `{"name":"Example","kind":"web","redirect_uris":["https://example.org/callback"]}`。
`kind` 也可为 `native`。停用保留客户端记录并拒绝新的授权及刷新。
