# 测试与发布验证

## 0.2.1 本地验证：已通过项目与待验证边界

记录日期：2026-12-11（Asia/Shanghai）。0.2.1仍未发布，本次跨平台新CI尚未完成。以下为本地实际结果，不继承0.2.0的通过记录。

| 项目 | 已确认结果 |
| --- | --- |
| Rust模块测试 | 116/116通过 |
| CLI集成测试 | 38/38通过 |
| MCP集成测试 | 11/11通过 |
| Rust合计 | **165/165通过** |
| Clippy / release构建 | 本地Windows通过，Clippy为 `-D warnings` |
| npm启动器测试 | 共21项：20通过、0失败，1项POSIX权限检查在Windows跳过 |
| 真实TTY首次引导 | 隔离profile中无参数运行，选择自定义env/data根并持久化全局.env，媒体Key留空，通过 |
| 异cwd配置发现 | 真实PTY选择两根后，从另一cwd以 --json 正确重新发现，全局配置持久化通过 |
| stdout重定向引导门控 | 通过：仅stdin/stderr为TTY而stdout重定向时，不启动向导且不创建配置 |
| Cargo源码包清单 | 37文件，仅有.env-sample及两个公开*.env-sample，无实际.env或会话 |
| 0.2.1多平台新CI | 待新运行，不声明全平台通过 |
| 0.2.1注册表发布 | 尚未执行 |

### 真实云登录与资源切换

用户本人完成Device Flow授权，登录成功。随后从 `https://www.mokeaigc.ai/mcp` 切换到 `https://www.mokeaigc.com/mcp`，再切回前者；各次token均通过验签和目标audience验证，refresh token轮换持久化成功。

授权scope仅为 `openid profile offline_access`。未调用受保护MCP业务API，因此不声明业务权限或业务调用通过。当前保留用户登录状态，没有执行真实logout或远端撤销。

实际用户SQLite会话库检查为schema 2、integrity ok。这证明本次会话持久化与库检查成功，不等于已执行真实用户库的迁移、损坏修复、恢复或清空演练。

本记录不包含用户subject、设备码、token、数据库内容或实际备份。真实会话保留在本地，不能进入源码或发布包。

### 配置与剩余验证

本地测试覆盖默认用户布局、全局两根、功能/动作配置、单文件模式、共享索引与机器接口。首次TTY引导使用隔离profile，实际选择自定义根并保存全局文件，没有媒体生成请求。

后续需完成当前提交的多平台CI、最终产物审计和0.2.1发布验收。MSRV1.89的声明不当作已单独运行该工具链的证据。

模板媒体服务仍没有真实生成或收费验证。OAuth登录和JWT audience成功不代表媒体账户有额度，也不代表受保护业务API权限通过。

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
