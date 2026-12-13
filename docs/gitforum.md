# GitForum 原生插件

GitForum 将论坛内容保存在独立的 [LIghtJUNction/gitforum](https://github.com/LIghtJUNction/gitforum) 仓库。LMM Extensions 负责实时验证个人账号，并通过 GitHub Contents API 提交帖子、评论和点赞；GitHub Actions 构建静态分页 JSON，LMM 控制台渲染 Markdown 和交互界面。Extensions 不创建论坛数据库、本地内容目录或仓库缓存。

## 启用条件

安装包含 GitForum 的 Extensions 与 Web 构建后，在现有 `host.modules` 中加入 `gitforum`，保留其他已启用模块。设置 `host.web_compat = true`、`host.public_origin = "https://api.lmm.best"`，并保留已配置的 Core 身份 RPC。不要把 `public_origin` 写在 `[gitforum]` 中。

配置独立的 GitHub 仓库和凭据：

```toml
[gitforum]
owner = "LIghtJUNction"
repository = "gitforum"
branch = "main"
site_url = "https://lightjunction.github.io/gitforum/"
token_file = "/etc/lmm.conf.d/secrets/extensions/gitforum-github-token"
author_key_file = "/etc/lmm.conf.d/secrets/extensions/gitforum-author-key"
```

两个文件均使用绝对路径，须为服务拥有的 0600 私密常规文件，且与 Host、Core 和其他模块凭据独立。GitHub token 使用只授权目标仓库的 fine-grained PAT，赋予 Contents 读写权限。作者密钥须是恰好 32 字节的原始随机数据，长期稳定保存；它把内部用户 ID 转换为公开的 HMAC 作者 ID，更换后旧点赞记录不会自动迁移。不要把 GitHub token、作者密钥或会话放入 Git 仓库。

缺少任意必要配置、选择了模块却未配置仓库，或配置仓库却未选择模块，启动都会失败。插件生命周期只能控制已完成配置并装配的模块；不能通过管理页面临时上传可执行代码。

## 请求路径

| 入口 | 用途 |
| --- | --- |
| `/forum` | 控制台论坛，支持浏览、发帖、评论和点赞 |
| `/forum/write` | 已登录用户的直接写入链接 |
| `GET /api/gitforum/context` | 当前公开作者与站点信息；可携带帖子 UUID |
| `POST /api/gitforum/posts` | 发帖 |
| `POST /api/gitforum/posts/<UUID>/comments` | 评论 |
| `PUT /api/gitforum/posts/<UUID>/like` | 明确点赞或取消点赞 |
| `PUT /api/gitforum/posts/<UUID>/status` | 关闭、标记已完成或重复、重新打开 |
| `DELETE /api/gitforum/posts/<UUID>` | 删除帖子并从论坛移除关联讨论 |
| `/extensions/v1/gitforum/...` | 原生模块入口；Host 与用户凭据分别传递 |

浏览器使用现有个人 `lmms_` 会话，每个请求都向 Core 重新验证。论坛用 Core 账户资料中的用户名公开署名，通过同源 `GET /api/user/self` 读取并与 RPC 验证的账号绑定。原生个人会话保留化名，所有会话继续使用稳定的 HMAC 作者 ID。API key 或 Host 服务 token 不能充当个人身份。原生模块调用时，Host 凭据由模块宿主验证，个人会话只从 `X-LMM-User-Credential` 传入。写入还要求 `Origin` 与 `host.public_origin` 完全一致。

部署时使用更新后的 `deployment/native/templates/native-plugin-settings-locations.conf`，让上述 API 按允许的方法进入现有 `@lmm_extensions_backend`。仍沿用部署自身的访问策略、TLS、认证头转发和准入限制。先用 `nginx -t` 验证完整配置，再正常 reload；不要用新的泛 `/api/` 代理覆盖既有路由。

## 管理帖子

平台管理员和站长可在帖子详情中打开「管理帖子」。关闭后仍可阅读、评论和点赞。处理重复反馈时，可以填写原帖链接或 UUID。若需继续跟进，选择「重新打开」会清除关闭原因和原帖引用。

每次请求都用 Core 返回的个人会话权限（平台等级 5 或 6）判断管理权。`GET /api/gitforum/context?post=<UUID>` 返回 `can_moderate`、`post.status` 和 `post.version`。更新状态和删除均需在 JSON 请求体中提供当前 `version`（Git blob SHA）。更新状态还需要 `status`（`open`、`completed`、`duplicate` 或 `closed`）。只有 `duplicate` 可附带 `duplicate_of`，值为另一篇有效原帖的 UUID。版本冲突时刷新详情再决定是否继续。

确认删除后，当前帖子文件中的标题和正文替换为 `[deleted]`，该 ID 永久保留，论坛停止接受评论、点赞和重新打开。下次 Pages 发布会移除帖子、回复、点赞和指向该帖的重复引用。公开 Git 历史、仓库里的回复和点赞文件仍保留，已缓存的页面可能暂时可见。

## 内容与发布

[GitHub Pages](https://lightjunction.github.io/gitforum/index.json) 发布分页列表、帖子详情、Markdown 和评论 JSON。控制台直接读取这些数据，跨域请求不发送凭据。发帖和评论使用弹窗，点赞在当前帖子内提交。GitHub 仓库 Pages 发布源设为 GitHub Actions。

写入回执确认 Git 已接受记录，`published:false` 表示该接口不确认页面部署。每 15 分钟有一次 Pages 定时检查，合并发布期间积累的提交。GitHub 调度与构建可能增加等待时间。部署失败时 Git 中的记录仍然存在。Git 提交作者和提交者使用 GitForum 署名，GitHub 写入认证仍使用所配置的凭据。静态站 `build.json` 记录已构建的提交 SHA，可与 GitHub 工作流核对。

客户端为帖子和评论生成一次 UUID。超时或提交结果未知时会冻结原内容，允许复制和显式重试同一提交；后端读取 GitHub 内容后判断是否已成功，避免重复帖子。后续重试遇到限流仍保留原提交。点赞使用明确的 `liked:true/false`，重试不会反向切换。切换账号或登录会话时，旧草稿与迟到响应不进入新会话。

正文最多 64 KiB UTF-8 字节，标题最多 200 个 Unicode 码点。当前版本将所有公开内容交给 Git 保存和审核，附件、在线编辑、实时推送不在这版范围内。同一仓库使用单个写入实例；本地限流不跨进程同步。

## 验证与上线核对

独立库运行 `go test -race ./...`；静态站运行 `npm test` 和 `npm run build`。本仓库的手动工作流 **GitForum integration checks** 验证配置装配、实时认证、插件启停、实际 Extensions 编译、Nginx 路由、写入状态及七语言资源，并执行完整 Web 构建与类型检查。

上线需要确认独立仓库已启用 Pages、两份私密凭据已配置、Extensions 与 Web 使用包含插件的构建、Nginx 模板已更新。依次验证读取上下文、创建测试帖子、评论、点赞和 Pages 对应提交发布，再删除测试内容及关联记录。没有完成这些线上步骤时，只能报告源码与构建已验证，不能把静态站可读当作写入插件已启用。
