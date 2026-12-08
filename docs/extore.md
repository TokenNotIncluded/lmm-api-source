# Extore（已归档）

[文档目录](README.md) · [归档索引](archive.md) · [商店模块](../services/extensions/internal/modules/store/README.md)

用户于 2026-12-08 决定归档 Extore，[GitHub 仓库](https://github.com/TokenNotIncluded/extore)已设为只读归档。Extore 的授权、导入、同步和原生插件已从当前功能装配中退役；替代后端的兑换码、文件与自动发货见 [GitStore 指南](gitstore.md)，实际完成证据见[项目进度](progress.md)。

## 当前行为

商城撤下 Extore 授权、连接和同步入口。旧 `/api/store/extore/*` 请求仍校验身份，已登录请求返回 HTTP 410 和 `STORE_EXTORE_ARCHIVED`；它们不会读写历史连接、调用 Extore 或撤销上游授权。旧授权回调在页面加载其他资源前清除查询参数并设置 `no-referrer`，不保存或交换授权码。

Extensions 不再读取 Extore 密封密钥或加载原生共享库。活动配置中的 `store.extore_key_file`、`store.extore_redirect_uri` 和 `[store.extore_plugin]` 会得到明确的归档错误；操作者应从活动配置移除这些字段，保留原有私密文件和受限备份。`--check-extore-plugin` 也直接返回归档错误，不打开配置或插件文件。

既有导入商品转为本地商店管理。商品、规格、库存、来源映射、订单、提货、退款和账务记录继续使用既有 Store 与 Core 合同；停用 Extore 不会删除这些记录、重新发行兑换码、自动退款或改变钱包余额。保留 `extore_flows`、`extore_connections`、`extore_products` 以及迁移历史，供旧交易与来源核对。

发行构建撤下 Extore gitlink、Rust 原生库和 purego 依赖。历史 HTTP 协议实现与相关合同测试暂留供兼容审阅，但不从应用配置或 Web API 装配；原生加载器仅保留无副作用的退役接口。

## 历史来源

| 材料 | 冻结原文 |
| --- | --- |
| 归档前集成、授权与验收合同 | [Extore 集成](https://github.com/TokenNotIncluded/lmm-api-source/blob/568573e0be2104cf708657a13d1c543c2832305c/docs/extore.md) |
| 归档前客户端与原生宿主 | [内部 Extore 实现](https://github.com/TokenNotIncluded/lmm-api-source/tree/568573e0be2104cf708657a13d1c543c2832305c/services/extensions/internal/extore) |
| 归档前授权和来源同步 | [Store 授权](https://github.com/TokenNotIncluded/lmm-api-source/blob/568573e0be2104cf708657a13d1c543c2832305c/services/extensions/internal/modules/store/extore.go) · [Store 同步](https://github.com/TokenNotIncluded/lmm-api-source/blob/568573e0be2104cf708657a13d1c543c2832305c/services/extensions/internal/modules/store/extore_sync.go) |
| Extore 固定依赖 | [cf3469dbe827afcfb2e3f054a63f7b9b7c40bc2b](https://github.com/TokenNotIncluded/extore/tree/cf3469dbe827afcfb2e3f054a63f7b9b7c40bc2b) · [原 pin](https://github.com/TokenNotIncluded/lmm-api-source/blob/568573e0be2104cf708657a13d1c543c2832305c/packaging/extore-plugin.json) |
| 原生集成的旧验收代码 | [原测试](https://github.com/TokenNotIncluded/lmm-api-source/blob/568573e0be2104cf708657a13d1c543c2832305c/services/extensions/internal/modules/store/extore_native_integration_test.go) |

这些材料保留归档前的协议、原生插件与部署流程。GitHub 只读归档和 LMM 集成退役已有对应记录；远端旧服务停用、上游授权撤销与生产配置变更按各自执行回执核对。

## 归档验证

云端验证应覆盖旧配置和原生入口明确拒绝、旧 API 的鉴权与 410、回调隐私清理、普通 Store 操作、订单提货退款以及新的发行清单。测试、构建、发布、安装和生产回读分别记录在实际提交的验证结果中；本页不把尚未运行的检查记为通过。
