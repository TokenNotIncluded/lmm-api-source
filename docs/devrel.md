# DevRel 公开开发者目录

DevRel 在 LMM API 的 `/devrel` 页面检索 GitHub 公开账号资料。列表、筛选、翻页和资料弹窗由现有 Web 渲染；数据由独立开源仓库 [LIghtJUNction/devrel](https://github.com/LIghtJUNction/devrel) 管理。GitHub Actions 增量采集并发布 JSON，现有 Extensions 程序读取这些静态文件并提供查询，不增加常驻采集服务或数据库。

## 数据如何流动

1. 采集任务从 GitHub 的 `GET /users?since=<id>` 持续枚举公开账号，按稳定数字 ID 去重。发现账号与补齐详情使用独立进度。
2. 详情任务通过 `GET /user/<id>` 读取公开资料，按 ETag 刷新；遵守请求预算、剩余额度和重试时间。更新只改动受影响的账号桶及文本索引分片。
3. 发布任务生成不可变快照和 `manifest.json`。小数据集由 GitHub Pages 直接承载 JSON；接近配置容量预算后，较大分片改用同一仓库的 GitHub Release JSON 资产，Pages 保留入口元数据。
4. Extensions 先读取清单，再按关键词定位候选桶，最后验证原始资料是否满足全部筛选。Web 展示实际返回的资料及元数据。

最高账号 ID 不是账号数量。`counts.indexed` 是已保存的不同 ID 数量，且等于 `ready + pending + unavailable`。尚未补齐的数值为 `null`，页面显示“—”；GitHub 已返回的零值显示“0”。未收集到的账号不能解释为不存在。全网索引是持续推进的采集目标，不是首次发布已经实现的覆盖率。

## 检索规则

分片读取方式借鉴 [Cargo sparse registry index](https://doc.rust-lang.org/cargo/reference/registry-index.html)：请求确定路径的数据文件，避免为每次查询下载整个索引。DevRel 的实际文本检索使用 Unicode 简单小写和每字段 1–3 个码点的连续片段索引。它不是 crates.io 网站搜索算法的复刻。

同一查询的文本条件采用 AND。候选桶只是减少读取量，最终仍在同一账号的原始字段上执行子串与范围判断。默认结果按稳定 GitHub 数字 ID 递增，不计算质量分、推荐分、热度分或排名。

为限制一次请求的工作量，每批最多扫描 64 个账号桶。若仍有候选桶，返回 `partial: true`、`has_more: true` 和下一游标；当前批没有匹配也允许继续检索。界面不会把这种空批显示成整个索引没有结果。

## URL 与 API

页面参数保留筛选和批次，复制链接、刷新及前进后退可以恢复状态。资料弹窗使用 `user=<numeric-id>`；关闭后保留筛选和批次。

```text
/devrel?q=rust&location=Shanghai&min_followers=10
/api/devrel/search?q=rust&location=Shanghai&min_followers=10&limit=20
/api/devrel/users/1
/api/devrel/manifest
```

| 参数 | 含义 |
| --- | --- |
| `q` | 最多 8 个空白分隔词；在 login、name、bio、company、location、blog、type 中检索 |
| `login`、`company`、`location` | 对应字段的子串过滤 |
| `type` | `User`、`Organization` 或 `Bot` |
| `profile` | `ready` 或 `pending`；不可用账号不进入普通搜索 |
| `min_followers`、`max_followers` | 关注者数量范围，含边界；未知值不冒充零 |
| `min_repos`、`max_repos` | 公开仓库数量范围，含边界 |
| `created_from`、`created_to` | 账号创建日期范围，格式 `YYYY-MM-DD` |
| `limit` | 每批结果上限，1–50，默认 20 |
| `after`、`generation` | 上批返回的数字 ID 游标和快照标识，必须来自同一快照 |

查询结果包含 `users`、`generation`、`generated_at`、`counts`、`sync`、`has_more`、`next_after`、`scanned_buckets` 和 `partial`。每条资料分为 GitHub 公开字段 `github` 与采集元数据 `meta`，后者包括状态、来源和抓取时间。

错误参数返回 HTTP 400。分页期间快照变化返回 409，Web 保留筛选并重新请求首批。未知 ID 返回 404；缺失或损坏的数据分片返回 502，不伪装成空目录。发布切换引起旧文件 404 时，读取器刷新清单并重试一次。

## Extensions 配置

在现有 `host.modules` 列表中加入 `"devrel"`，保留已选的其他模块。Web 兼容入口使用 `host.web_compat = true`。

```toml
[devrel]
site_url = "https://lightjunction.github.io/devrel/"
repository = "https://github.com/LIghtJUNction/devrel"
```

源地址必须是 HTTPS GitHub Pages 路径；绝对分片地址仅接受所配置仓库的 GitHub Release JSON。读取器有文件大小、缓存和超时限制。这里不配置 GitHub 写令牌、个人令牌或数据库凭据；采集写权限只在独立仓库的 Actions 任务内使用。

模块进入现有插件生命周期。停用 DevRel 后，其 Web API 不继续读取数据。部署沿用现有 Extensions、静态 Web 与 Nginx 路由，不增加进程；Nginx 精确开放 manifest、search 和数字 ID 详情的读取入口。

## 验证与维护

`.github/workflows/devrel-checks.yml` 在 GitHub 托管 runner 编译实际 Extensions 和 Web，验证搜索、配置、插件启停、URL 状态、七种语言资源及浏览器交互。独立数据仓库维护采集、检查点恢复、发布容量与分片增量测试。

独立仓库的 [协议](https://github.com/LIghtJUNction/devrel/blob/main/PROTOCOL.md) 定义持久数据格式、Unicode 归一化、分片路径及快照语义。变更生产者或读取器时，需要一起验证协议兼容性；不得只依据合成数据宣称已完成实际 GitHub 全网同步。

公开接口依据：[GitHub Users API](https://docs.github.com/en/rest/users/users)、[REST 请求额度](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api)、[请求与重试建议](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api)、[GitHub Pages 限制](https://docs.github.com/en/pages/getting-started-with-github-pages/github-pages-limits)。
