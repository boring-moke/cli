# 测试与发布验证

## 0.2.2 本地验证：自动图片模型与 HTTP 404

记录日期：2026-12-11（Asia/Shanghai）。本次0.2.2修复仅在Windows本地验证；本版新的多平台CI、npm上传与真实注册表安装尚未执行。

- 现场 `GET /v1/models` 成功，返回 13 个模型；旧默认 `gpt-image-2-c` 不在列表中。默认改为 `auto`，从服务实际返回的 GPT Image 数字版本中选择最新型号；当前结果为 `gpt-image-2.6-sunburst`。
- 0.2.2 本地 Rust 共 189 项通过：134 模块测试、44 CLI 进程集成、11 MCP，包含恢复提示的二级配置与显式文件回归。格式检查、Clippy `-D warnings` 和双入口 release 构建通过。npm 20 项通过，1 项 POSIX 权限检查在 Windows 跳过。
- 自动选择覆盖数值版本比较、同版本时间与确定性排序、异常 ID 过滤、无候选拒绝；显式型号不查询。新任务只解析一次，同 ID 重跑与恢复固定原型号，dry-run 离线，视频使用自身型号。
- HTTP 404、模型错误标识过滤、诊断持久化、同 ID 禁止重复 POST，以及下载失败只重下载均有回归测试。
- 本轮经授权实际生成 1 张 `Dragon`，`low / 1024×1024`，自动选中 `gpt-image-2.6-sunburst`，退出码 0。保存文件为 PNG，实际尺寸 1024×1024、1,777,026 字节，SHA-256 为 `687a55d3e21570c55651f538e0194ca16ceb985d6e1d69186c01660cbb533c9f`。已检查画面为龙，未执行编辑或视频请求。
- 在网络代理阻断条件下，通过 npm 全局入口恢复这条已完成请求，原型号、文件哈希和任务日志时间均不变，使用已有缓存，无新生成请求。
- 先前自动模型调试构建已通过原生与 npm 双入口、全新 prefix/cache 离线安装、配置层级、stdin Key、MCP 五工具、SQLite v2 smoke，Key 原样保留。本轮正式 0.2.2 包的安装验收将在 CI 产物完成后执行。

以下为已发布 0.2.1 / 0.2.0 的历史验收记录。

## 0.2.1：本地、四平台CI、注册表及安装全部验收通过

记录日期：2026-12-11（Asia/Shanghai）。源码提交 [3280797](https://github.com/boring-moke/cli/commit/3280797)，[CI运行48643095574](https://github.com/boring-moke/cli/actions/runs/48643095574) 四目标的测试、原生release构建和npm打包全部成功。

| 目标 | Rust测试 | npm测试 |
| --- | --- | --- |
| Windows x64 | 165通过 = 116模块 + 38CLI + 11MCP | 20通过、1项POSIX权限检查跳过 |
| Linux x64 GNU | 173通过 = 124模块 + 38CLI + 11MCP | 15通过、6项平台特定检查跳过 |
| macOS 26 arm64 | 173通过 = 124模块 + 38CLI + 11MCP | 15通过、6项平台特定检查跳过 |
| macOS 15 x64 | 173通过 = 124模块 + 38CLI + 11MCP | 15通过、6项平台特定检查跳过 |

平台跳过不代替原生构建；四个目标均另行执行真实release编译和平台包生成。本地WindowsClippy -D warnings与release构建通过，首次运行和重定向门控已实测。

### 包审计与离线安装

- 五个tgz审计通过：主包7文件，四个原生包各5文件。
- PE/ELF/Mach-O架构、SHA-256、POSIX 0755及发布范围检查通过，无真实.env、数据库、备份或用户会话。
- Windows CI tgz在独立global prefix中禁用安装脚本离线安装成功。
- 新smoke覆盖：全局bootstrap、一级/二级Key、异cwd发现、dry-run按动作输出、MCP五工具、隔离profile未登录状态、SQLite schema2迁移与check。
- 本机原生程序已升级为0.2.1，auth status也验证通过，用户会话继续保留。
- Cargo源码包清单37文件，仅含.env-sample和两个公开*.env-sample。

### 真实登录与首次运行

用户本人完成Device Flow授权。资源.ai → .com → .ai刷新均通过验签和目标audience验证，refresh token持久轮换成功。实际用户SQLite会话库schema2、integrity ok。

scope仅openid profile offline_access。没有调用受保护MCP业务API，不声明业务权限或业务调用通过；没有执行真实logout/远端撤销，保持用户登录。

隔离profile真实PTY无参数向导选择自定义env/data根并保存全局.env，Key留空。异cwd --json重新发现正确。仅stdin/stderr为TTY而stdout重定向时，不启动向导、不创建配置，实测通过。

本记录不包含用户身份标识、设备码、token、实际数据库内容或备份。真实用户库的破坏性恢复/清空不作为发布测试。

### 真实注册表与全局安装验收

五个0.2.1包均取得实际上传成功回执。公开元数据的发布账户rytesa已核对，五个真实tarball GET/SRI/SHA-256与CI产物匹配，npm dist-tags latest为0.2.1。

全新空prefix/cache从官方registry安装0.2.1成功，增加主包和匹配平台包2项，禁用安装脚本并包含optional依赖。双cmd入口版本0.2.1，smoke-registry状态passed：隔离bootstrap、自定义env/data根、功能与动作stdin Key、异cwd、dry-run动作输出、MCP五工具、隔离未登录状态与SQLite schema2迁移/check均通过，没有收费媒体或clear操作。

当前用户全局npm安装0.2.1也成功，显式bmcli.cmd、boring-moke-cli.cmd版本与全局列表均确认0.2.1。原有Cargo原生0.2.1仍在PATH优先且已验证。新npm入口auth status返回authenticated、session_present=true、退出码0，既有真实登录保留；没有打印令牌/身份，也没有额外refresh、logout或clear。

npmREADME与已上传tgz冻结不变。

crates.io、GitHub Releases、winget、Homebrew仍未发布或上架。模板媒体服务没有真实生成/收费测试；云登录成功不代表媒体额度或受保护业务API权限。MSRV1.89是源码声明，不声称本轮单独使用该最低工具链运行。

## 0.2.0 已发布的完整验收

以下是0.2.0历史事实，保留原版本、源码和CI身份，不把新设计回写到旧版证据中。


记录日期：2026-12-11（Asia/Shanghai）。npm 主包与四个平台包已发布；五包注册表 SRI 与真实在线安装 smoke 均已通过。crates.io 未发布，本轮没有媒体服务调用或收费生成。

### 发布源码与四平台 CI

源码：[ee0a351](https://github.com/boring-moke/cli/commit/ee0a351)。

| 目标 | CI 结果 | Rust 测试 | npm 测试 |
| --- | --- | --- | --- |
| Windows x64 MSVC | 通过，运行 48630441886 | 95 = 52 模块 + 33 CLI + 10 MCP | 19 通过，1 项 POSIX 权限检查跳过 |
| Linux x64 GNU | 通过，运行 48630441886 | 98 = 55 模块 + 33 CLI + 10 MCP | 15 通过，5 跳过 |
| macOS x64 | 通过，运行 48630441886 | 98 = 55 模块 + 33 CLI + 10 MCP | 15 通过，5 跳过 |
| macOS arm64 | 通过，运行 48632646551 | 98 = 55 模块 + 33 CLI + 10 MCP | 15 通过，5 跳过 |

[运行 48630441886](https://github.com/boring-moke/cli/actions/runs/48630441886) 的 ARM 任务因 GitHub 容量问题排队约 15 分钟后被取消。仅改工作流的 [e1ad2bd](https://github.com/boring-moke/cli/commit/e1ad2bd) 用可选 ARM 重试，在 [运行 48632646551](https://github.com/boring-moke/cli/actions/runs/48632646551) 的 macOS 26 ARM 上全部成功。两提交的 `src/`、`Cargo.toml`、`Cargo.lock` 与 npm 源码树一致。

Unix npm 的 5 项跳过为 4 项 Windows 构建器检查和 1 项 Windows 原生泄漏检查；每个 Unix 目标的真实编译与打包另有独立步骤，不是用跳过代替平台构建。

### 本地与实际产物

| 检查 | 结果 |
| --- | --- |
| 本地 Windows Rust | 95/95 通过 |
| Clippy | `-D warnings` 通过 |
| 真实 PTY 隐藏输入 | 通过：输入不回显，JSON 不回传 Key |
| 默认用户目录 / stdin / 配置保留 / 原子更新 | 已覆盖 |
| 五个 npm tgz | 审计通过：主包 7 文件、平台包各 5 文件 |
| 二进制和权限 | PE / ELF / Mach-O、目标、SHA-256 和 POSIX 0755 通过 |
| 配置排除 | 仅有空 Key `.env-sample`，无实际 `.env` 或用户密钥 |
| Windows CI tgz 离线安装 | global prefix + ignore-scripts 通过 |
| 离线安装后 smoke | 两个入口、config init、stdin Key、dry-run、MCP 五工具通过 |
| npm 实际发布 | 账户 rytesa，五包均成功发布 0.2.0 |
| 注册表 SRI 核对 | 通过：五包公开元数据及 SRI 均匹配 CI tarball |
| 注册表在线安装 smoke | 通过：全新 prefix/cache，--ignore-scripts --include=optional，CLI / 双入口 / 配置 / stdin Key / dry-run / MCP 五工具 |
| crates.io / GitHub Releases / winget / Homebrew | 未发布或上架 |
| 媒体服务真实调用 | 本轮未执行 |

npm 主包：[boring-moke-cli](https://www.npmjs.com/package/boring-moke-cli)。五包公开元数据与发布账户 rytesa 已核对，四个平台二进制 tgz 均返回 HTTP 200。上传回执、CI 产物审计与真实注册表安装均已取得本轮证据。

### 配置与恢复验收

默认只选择用户配置目录中的一个 `.env`：

- Windows：`%APPDATA%\boring-moke-cli\image-generator\.env`。
- macOS：`$HOME/Library/Application Support/boring-moke-cli/image-generator/.env`。
- Linux：`${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli/image-generator/.env`。

不自动读取 cwd 的文件。显式 `--env-file` 相对 cwd，数据相对所选文件父目录，已有项目 Key 不自动迁移。

`config set-key` 隐藏输入，`--stdin` 允许单行及末尾换行，Key 不进入命令参数或 JSON。缺失文件自动创建模板，已有文件仅更新 Key。`config init` 空模板拒绝覆盖。

回归包括字段/BOM/路径、非法参数在提交前失败、稳定 ID、素材哈希、文件锁、未知 POST 防重提、查询和下载恢复、并发/顺序/部分失败、CLI JSON/退出码、MCP 五工具及配置路径传递。

### 服务验证范围

模板地址为 `https://api.ccimz.com`，模型为 `gpt-image-2-c`。本轮没有真实服务只读调用或收费媒体生成，不证明接口、模型权限、视频参数或媒体效果。模拟字节和安装成功不能当作真实生成证据。

同步 HTTP 可能延迟本地中断，MCP 长调用使后续协议消息排队，测试不提供远端即时取消或退款保证。
