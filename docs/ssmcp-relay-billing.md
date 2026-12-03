# ssmcpd 个人中继计费

ssmcpd 和 Meter 独立运行。ssmcpd 保持官方发行版，继续用原生 Meter 协议统计上传和下载。启用 Meter 的 LMM 钱包配置后，已经认证的中继流量通过 Unix socket 交给 Core 计费。Meter 根据 Core 的回执放行流量。MCP 挂载、OAuth 和路径由 SSMCP 提供。

## 配置钱包扣费

由 Core 数据库的 schema owner 在一个事务内应用 [可选流量计费 schema](../services/core/schema/ssmcp_relay_billing.sql)，并用 [授权脚本](../deployment/postgres/grant-ssmcp-relay-runtime.sql) 向现有的 Core runtime 角色授予执行权限。应用启动只检查权限。计费数据库与现有 LMM 钱包使用同一个 Core PostgreSQL 实例。

管理员在该实例中设置费率并绑定已同意使用站内钱包的个人用户。Meter 的 GitHub 数字 ID 和 LMM 用户 ID 来自各自的身份系统。例如，以下语句把 GitHub 测试身份 `823` 绑定到 LMM 测试用户 `31`，费率为 1 USD / GiB。

```sql
INSERT INTO core_ssmcp_relay.tariff (singleton, credits_per_gib)
VALUES (TRUE, 500000)
ON CONFLICT (singleton) DO UPDATE SET credits_per_gib = EXCLUDED.credits_per_gib;

INSERT INTO core_ssmcp_relay.accounts (meter_subject, user_id)
VALUES ('823', 31);
```

费率单位为站内积分每 GiB，500,000 积分等于 1 USD，0 表示免费中继。费率更新适用于后续流量。管理员可将绑定的 `enabled` 设为 `FALSE` 来停止该用户的中继扣费和放行。离线设置由数据库 owner 更新，运行态角色仅能提交计量。

Core 的配置文件示例。

```toml
[ssmcp_relay]
socket = "/run/lmm/private.sock"
token_file = "/etc/lmm/credentials/ssmcp-relay"
shared_group_id = 961
```

如 Core 已有私有服务使用 Unix socket，复用该路径和共享组。Meter 进程需要该 socket 的组权限，且自身持有独立的计量凭据。Meter 的配置示例。

```toml
[lmm_wallet]
socket = "/run/lmm/private.sock"
token_env = "METER_LMM_RELAY_TOKEN"

[commerce]
enabled = false
```

环境变量和 Core 凭据文件包含相同的独立密钥。保持 Core 的钱包计量路径为私有服务。正式部署先给隔离的测试身份绑定钱包并实测。

## 结算和回执

每个 UTC 自然月以 `max(累计上传字节, 累计下载字节)` 计费。Core 按计费字节增量乘以每 GiB 费率，将不足 1 积分的余数结转到本月下一次请求。相同中继事件的重发返回原决定。同一事件改了字节数、方向或身份时拒绝。余额不足时返回 HTTP 402，计量和余额均保持原值。钱包扣款、用量和账本编号在同一事务提交。

逐帧准入发生在实际转发前。如果 Core 已提交但连接随后断开，该帧可能已被计费。Meter 对钱包通信失败用原事件编号重试一次。生产观测需要同时检查传输中断和计量回执。

挂载树的后续 Web 页面使用 SSMCP 原生 Meta MCP 目录列表。由当前用户的 OAuth 授权决定可浏览的树，目录展开只请求该目录的子项。
