# 0.2.2 架构与边界

| 模块 | 责任 |
| --- | --- |
| 原生入口 / lib | 两个等价命令与共享执行入口 |
| cli | 分层参数、路由、结果、请求清单 |
| paths / config | appHome 全局根、公开登录参数、功能与动作覆盖 |
| models | 从服务列表按数值版本与创建时间选择 GPT Image 具体型号 |
| setup | TTY 首次引导和显式设置；不覆盖已有配置 |
| media | blocking reqwest/rustls、预检、并发、持久状态、查询和下载 |
| models | 服务实际模型ID过滤、数字版本与同版本确定性排序 |
| mcp | 五工具、逐行 JSON-RPC、默认层级或显式单文件模式 |
| auth | 第一方 Native Device Flow、按资源验证 token、脱敏状态与退出 |
| store | 全局 SQLite 会话、schema、备份与维护 |

## 配置与任务位置

全局 `appHome/.env` 记录 envRoot / dataRoot 与公开 Logto 参数。默认根是 appHome/env、appHome/data。功能文件与动作文件逐层覆盖媒体字段；功能四键允许数据位置，动作仅三媒体键，禁止数据覆盖。

请求索引在功能级共享，媒体输出在各动作 outputs；别名归一化到同一功能目录。显式 `--env-file` 保持单文件模式，不合并层级。默认 MCP 子调用按动作加载层级，只有显式单文件模式传入该文件路径。

`BMCLI_IMAGE_MODEL=auto` 在新图片任务的本地预检后查询模型列表，选定具体型号再保存请求清单。批次共享一个型号；同 ID 重跑或恢复使用清单中的型号，dry-run 不查询，显式型号直接使用。

## 云会话与 SQLite

会话保存在 `dataRoot/bmcli.sqlite3`，不受功能 `--data-dir` 影响。全局配置不保存 access/refresh token 或 App Secret。两个 resource 各自验证 JWT audience，不能复用另一资源 token。

schema v1 → v2 在私有备份后事务升级，保留原会话并增加身份字段。未来版本拒降级；修复不清空冒充成功。restore 保护恢复前状态，clear --force 仅处理数据库，保留 env、媒体和备份。

## 交互与机器模式

TTY 无动作根 / ig 在缺少配置或数据时引导；显式 setup 可主动运行。非 TTY、JSON、MCP、帮助、版本与 dry-run 不自动引导，返回 actionable 信息与 `nextCommand`。云登录只在显式 auth 命令中由用户授权，不能借媒体工具触发隐藏登录。

## 媒体恢复与中断

先预检，再记录 submitting 后提交。未知 POST 不自动重提；已知视频继续查询，下载失败重存原结果。请求身份绑定参数、服务和模型，输出按哈希检查。相同 ID 的跨进程锁和功能共享索引防止动作别名导致重复提交。

媒体并发最大 3，批次保序且保留成功项。期限包含排队等待，预检另有期限。同步网络阻塞可能延迟处理取消，MCP 顺序处理使后续消息排队；不保证即时远端取消或退款。

各版本实际验证范围见测试记录；不把历史CI当成本版CI证据。目录细节见 [CONFIGURATION.md](CONFIGURATION.md)，登录见 [AUTH.md](AUTH.md)，数据库维护见 [DATABASE.md](DATABASE.md)。
