# ssmcpd 中继流量

用户在 `/ssmcp` 获取 MCP 地址、浏览挂载和管理流量。MCP 客户端使用 LMM 专用 ssmcpd 的 `https://api.lmm.best/mcp`。LMM 使用站内身份、专用 Meter 和钱包配置。独立站点的账号、会话和购买记录不作为 LMM 的数据源。ssmcpd 保持官方发行版，用原生 Meter 协议提交上传和下载流量。安装版 ssmcp、ssmcpd 和 Meter 分别运行。网页通过 Meter 的 GitHub OAuth 浏览用户可访问的原生挂载树。

## 流量政策

每个账号每个 UTC 自然月免费 1 GiB。使用量取当月累计上传和累计下载的较大值。超出免费额度后扣除已购流量。已购余额跨月保留，每包 1 GiB，使用站内钱包支付 1 USD（500,000 账本单位）。管理员可以在 `/ssmcp` 设置累计售卖上限。额度用尽后停止接受新购买，已购余额继续可用。用户可以用站点已开启的付款渠道充值，再使用站内余额购买。

购买必须绑定当前启用的 GitHub 登录身份。Meter 和 LMM 使用同一个 GitHub 数字 ID。钱包扣款、购买回执、全站售出数量和用户包余额在一个事务内提交。重复提交相同购买编号返回原结果。余额不足、尚未绑定或售罄时没有扣款。流量耗尽返回 HTTP 402。字节准入发生在实际转发前，已准入的流量可能在随后连接断开时仍被计入。

## 部署

由数据库 owner 明确应用 [可选计量 schema](../services/core/schema/ssmcp_relay_billing.sql) 和 [运行权限](../deployment/postgres/grant-ssmcp-relay-runtime.sql)。默认不售卖，管理员设置总量后开始售卖。

Core 私有计量提供独立的 Unix socket 凭据。已有 Core 私有服务时使用同一个 socket 和共享组。

```toml
[ssmcp_relay]
socket = "/run/lmm/private.sock"
token_file = "/etc/lmm/credentials/ssmcp-relay"
shared_group_id = 961
```

Meter 进程需要该 socket 的组权限，其环境变量值与 Core 私有凭据文件一致。使用独立的 Meter 配置和 OAuth 回调域名。通过隔离账号检查免费额度、钱包购买、售罄和余额不足，再将生产协议入口接入该 Meter。

```toml
[lmm_wallet]
socket = "/run/lmm/private.sock"
token_env = "METER_LMM_RELAY_TOKEN"

[commerce]
enabled = false
```
