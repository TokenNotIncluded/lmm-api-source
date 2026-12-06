# 渠道亲和缓存容量：Core 91 → 92

固定过程 `core-route-affinity-capacity-v1` 在 PostgreSQL 18 的精确 Core 91
前置合同上增加第 92 个组件 `route-affinity-capacity`。由具备 owner 授权的
离线 installer 显式执行；普通启动只检查合同，不执行 DDL 或补授权。更早版本
须沿用对应升级链，不能直接套用本过程。

带有 SSMCP 商店计量扩展的 Core 91 使用同一过程。请求的
`predecessor_catalog_sha256` 填写实际完整目录的固定摘要
`e2ee60631ac211de53b4c8cedc0529e061a3b9c73382f980ba39b8cb7581c317`。
迁移成功后核对完整目录摘要
`b3cb9b57f2adb549db8bb3fe1eb16284630cd7d231379ad256f275edafa4709b`，
以及现有计量数据和权限的保留。基础组件清单摘要沿用同一组固定值。

## 容量如何生效

| 当前状态 | 行为 |
| --- | --- |
| 降低 `max_entries` | 发布事务按 `touched_at DESC, key_sha256` 保留容量内记录；升级时也应用已发布上限。 |
| 已发布配置禁用或移除亲和策略 | 清空缓存；旧请求完成后也不续期或插入。 |
| 没有持久发布记录 | 升级保留现存缓存；运行时写入仍使用请求 Binding 的容量。 |
| 请求保留旧 Binding | 成功写入先取得与发布过程相同的事务锁，再读取当前已发布容量，不能恢复旧上限。 |

实现见[容量 SQL](../services/core/schema/route_affinity_capacity.sql)和
[成功回调](../services/core/src/routing/affinity/store.rs)。

## 操作步骤

1. 先按既有维护流程停止业务写入，关闭 runtime 登录并排空其他连接。
   installer 为 `LOGIN/NOINHERIT`，通过显式 `SET ROLE` 使用 `NOLOGIN` owner。
   升级器检查这些前提，不代替运维停服。
2. 保存完整原始 [UpgradeRequest v1](../services/core/src/core_schema/upgrade.rs)：
   固定 `upgrade_id`，绑定真实数据库身份、四个独立角色及前后合同摘要。
   前置值见[升级过程](../services/core/src/core_schema/upgrade/route_affinity_capacity.rs)，
   后继值见[固定目标](../services/core/src/core_schema/upgrade/route_affinity_capacity_target.json)。
   用该版本 `lmm-core schema-manifest` 的完整 stdout（含结尾换行）核对 SHA-256；
   目标未捕获或摘要不匹配时停止，不自行替换固定值。
3. 使用私有 installer 配置和请求文件执行下列入口，路径替换为本次维护文件。
   不把密码、连接串或应用密钥放入请求和命令行。

   ```sh
   lmm-core --config /absolute/installer.toml upgrade-db < /private/core91-to-core92.json
   ```

4. 保存 JSON 回执，核对原 `upgrade_id`、`components: 92` 和状态
   `committed`／`already_committed`。后续合同、权限检查及恢复服务遵循
   [通用安装边界](core-migration.md#安装权限与结构升级)。

## 数据、权限与失败恢复

除上述缓存裁剪外，升级逐项保持旧业务行、序列状态、所有权及权限；回执保留完整
升级前数据摘要。仅已具备旧缓存完整写权限的 runtime 获得两个容量／锁函数的
`EXECUTE`，不获得新内部表权限。不可修改的
`core_meta.route_affinity_capacity_upgrades` 回执仅供 owner 访问。

DDL、裁剪、授权和回执在同一事务内完成。提交前校验或 SQL 失败会回滚；提交确认
丢失则返回 `unknown`，不能据此断言回滚。保持离线隔离，用完整原请求和原
`upgrade_id` 重试；匹配的已提交回执返回 `already_committed`。更换 ID、请求、
数据库身份或合同不构成恢复。恢复判定见[共享升级引擎](../services/core/src/core_schema/upgrade/suffix.rs)。
