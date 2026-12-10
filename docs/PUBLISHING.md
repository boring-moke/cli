# npm 与 crates.io 发布说明

## 状态与包范围

包名 `boring-moke-cli`，版本 `0.2.0`，源码许可 `MIT OR Apache-2.0`。源码仓库为 [boring-moke/cli](https://github.com/boring-moke/cli)，Git 地址为 `https://github.com/boring-moke/cli.git`。npm 与 crates.io 尚未上传；源码上传和本地安装不代表已发布注册表包。

npm 为 AI 应用主要安装渠道，crates.io 供 Rust 用户从源码安装。二者均可调用普通 CLI 或 MCP stdio。后续可准备 GitHub Releases、winget、Homebrew，当前未宣称上架。

实际 `.env`、Key、任务记录、媒体和本地测试日志不进入发布包；只发布无秘密 `.env-sample`。Cargo 白名单含源码、测试、示例、公共文档、双 LICENSE 与来源说明。完整本地交付另保留测试报告。

## npm 包和检查

主包目录 `npm/boring-moke-cli`，启动器为 `bin/bmcli.cjs`。Node.js 要求 22+。主包以精确 0.2.0 依赖以下平台包，没有 postinstall、运行时下载或 Cargo 编译：

- `boring-moke-cli-win32-x64`
- `boring-moke-cli-linux-x64-gnu`
- `boring-moke-cli-darwin-arm64`
- `boring-moke-cli-darwin-x64`

平台包位于 `npm/platform-packages/`，包含一个 `bin/bmcli[.exe]` 和双许可证。Windows 本地生成示例：

```powershell
node npm/build-platform-package.mjs --target x86_64-pc-windows-msvc --binary target/release/bmcli.exe --output-dir npm/platform-packages
node --test npm/tests/*.test.cjs
npm pack ./npm/platform-packages/boring-moke-cli-win32-x64 --dry-run --json
npm pack ./npm/boring-moke-cli --dry-run --json
```

脚本拒绝覆盖已有平台目录；重复构建使用新的输出目录。其他平台必须在对应 runner 编译并验证，不能改名替代。当前缺少已验证的 Linux / macOS 产物，不能据此宣称全平台发布就绪。

维护者在本人终端完成账户登录及所需验证：

```powershell
npm login
npm whoami
```

凭证、密码和验证码不发到聊天或源码。依 npm 的现行账户规则完成发布验证。[npm 登录](https://docs.npmjs.com/cli/v11/commands/npm-login)

对每个准备好的包先执行 `npm publish --dry-run --access public`，核对清单和二进制。完整四平台发布时先平台包，最后主包：

```powershell
npm publish ./npm/platform-packages/boring-moke-cli-win32-x64 --access public
npm publish ./npm/platform-packages/boring-moke-cli-linux-x64-gnu --access public
npm publish ./npm/platform-packages/boring-moke-cli-darwin-arm64 --access public
npm publish ./npm/platform-packages/boring-moke-cli-darwin-x64 --access public
npm publish ./npm/boring-moke-cli --access public
```

当前缺少发布凭证与部分平台产物，以上是维护者操作说明，不表示已上传。发布后以干净环境验证：

```powershell
npm i -g boring-moke-cli@0.2.0
bmcli --version
boring-moke-cli --version
bmcli ig generate --prompt "海边的猫" --dry-run --json
```

普通用户再在本机初始化 `.env` 并填写自己的服务 Key。测试模板服务的真实连通需独立记录，不能以安装成功代替。

## Cargo 包检查与发布

```powershell
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo package --list --locked
cargo publish --dry-run --locked
```

`--dry-run` 完成检查、打包、解包和编译验证但不上传，产物在 `target/package`。检查解包清单中有 `.env-sample` 且没有实际 `.env`。[Cargo 打包流程](https://doc.rust-lang.org/cargo/reference/publishing.html#packaging-a-crate)

crates.io 首次发布需账号、验证邮箱和发布权限；名称与版本由注册表管理，已上传版本通常不可覆盖。维护者只在本人终端私密输入令牌：[Cargo 发布指南](https://doc.rust-lang.org/cargo/reference/publishing.html)

```powershell
cargo login --registry crates-io
cargo publish --locked --registry crates-io
```

发布后可验证 `cargo install boring-moke-cli --version 0.2.0 --locked`。未配置令牌时不执行真实上传，后续修订使用新版本。

注册表安装不读取项目级 Cargo 配置，Windows 静态 CRT 的保证范围见 [DISTRIBUTION.md](DISTRIBUTION.md)。本项目工作流只构建、测试和上传工件，不自动发布。

## 本轮发布准备结果

| 项目 | 实际结果 |
| --- | --- |
| Cargo / npm 包清单与 `.env` 排除 | 通过：Cargo 28 文件只含 `.env-sample`；npm 主包 7 文件、平台包 5 文件，实际密钥和根/嵌套 `.env` 均不打包 |
| Rust、npm、MCP 离线回归 | Rust 80 项通过；npm 19 项通过、1 项 POSIX 检查在 Windows 跳过 |
| 本地安装和配置模板 smoke | 通过：离线且禁用安装脚本安装、异 cwd 显式 `.env`、MCP 五工具和缺 Key 错误处理 |
| 模板服务真实网络验证 | 未执行，无新服务 Key |
| npm / crates.io 真实上传 | 未执行 |

本轮没有媒体生成收费请求。源码双许可和第三方范围见 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。
