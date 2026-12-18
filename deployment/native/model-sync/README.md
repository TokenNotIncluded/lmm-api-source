# 模型目录自动更新

在共用 PostgreSQL 的站点只给一台主机安装定时器。每小时整点和半点检查，随机延后最多 90 秒。管理员页面原有的自动发现开关仍单独工作。此任务按主机策略选择可自动发布的渠道，不需要保存管理员登录信息。

## 选择范围

- 首次初始化冻结当前目录、现有路由和待审名单。之后只处理新增 ID。即使管理页面先刷新了上游目录，任务也能找到新 ID。不会删除旧模型、重开停用路由或覆盖人工调价。
- 只读取 Core 原配置中已绑定到同一渠道和同一 HTTPS 地址的凭据。禁用代理与重定向。只请求模型和报价接口，不发送推理请求。
- `paid` 和 `free` 以 OpenRouter 的精确 ID、活跃标准端点和文本费率为准。`:free` 必须所有可计量费用均为零。还原促销折扣，逐项取多供应商、分时价格的上界，保留输入长度阶梯。拒绝按请求计价、未知费用、非文本输出和缺失报价。没有单列的缓存写入时长采用 Core 的统一文本写入价。文本价格核对不覆盖原生工具、搜索、媒体或未公开的采购价。
- `gpt` 对应精确的 `openai/<ID>` 标准报价，沿用当前分组倍率。公开价不能证明折扣渠道的实际采购成本。`claude` 还要求站内已有匹配的原生价和独立的一小时缓存写入费率。不会自动推测别名或时长价格。
- 只跟踪任务新增的报价。初始化选择 `adopt_matching_feed_prices` 时，也接管此前通过相同来源导入且逐项匹配的单渠道目录价。既有原生价、人工价、共享价部分缺失、分档变化、单次降至一半以下或涨至两倍以上均不自动改价。异常记录到 `held`，下次重新核对。已下架、无法访问或突然收费的免费模型需要运营人员复核，任务不会自动删改这些路由。
- 每轮最多查询 `max_quotes` 个不同报价，按游标轮转。每次最多发布 `max_changes` 项。用 `paused_channels` 暂停指定渠道，用 `exclude_models` 排除精确站内 ID。渠道、来源、模板或倍率调整后需要核对策略指纹。不要删除历史状态来重置规则。

## 运行和恢复

要求系统提供 Python 3.11+、systemd、原生 Core 和 PostgreSQL 工具。单次任务用服务账户读取上游，用本地 PostgreSQL 账户在 Core 所有者角色下执行受限的版本发布。判断有变化后，才在临时目录初始化独立数据库。隔离库使用临时凭据和模拟供应商密钥，运行生产同一份 Core 二进制，验证预览摘要、价格编译、登录态价格投影、回滚以及重放。生产通过原生发布函数在同一事务内比较完整快照、继承渠道健康状态并回读，版本冲突即放弃。无变化时不发布。

将本目录的 `sync.py`、`catalog.py`、`provider.py`、`preflight.py`、`release.py` 与源码同一版本的 `scripts/check_model_costs.py` 和 `scripts/model-price-catalog.py` 安装在 `/usr/local/lib/lmm-model-sync`，目录及代码归 root 所有。将 `deployment/postgres/grant-core-runtime.sql` 以 `grants.sql` 为名放在同一目录，保留同目录的 `verify-channel-observations-owner.sql`。这两个文件只在隔离库执行。将两个 systemd 单元放在 `/etc/systemd/system/`。

在仅 root 可读的 `/etc/lmm-model-sync/` 中保存 `site.toml` 和根据样例替换的 `policy.toml`。站点文件使用以下字段。

```toml
database = "example_core"
core_config = "/etc/lmm/core.toml"
core = "/usr/local/bin/lmm-core"
service = "lmm-core.service"
port = 3101
state = "/var/lib/lmm-model-sync"
```

在源码目录执行 `python3 -B -m unittest discover`。部署时先确认服务已就绪、二进制与正在运行的实例一致、模板路由的协议与分组正确。初装只初始化一次。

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

`last.json` 记录最近一次结果，`state.json` 保存历史 ID 和托管指纹。保留最近 12 份变更前快照。不要把状态目录提交到仓库。需要停止时执行 `systemctl disable --now lmm-model-sync.timer`，等正在执行的单次任务结束。确认当前版本和最新发布摘要与快照匹配后，用同一组参数执行 `python3 -EBs "$@" --rollback 当前路由版本号`。回退会生成新版本，保留其间已发生的交易记录。
