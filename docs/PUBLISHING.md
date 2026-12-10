# npm 与 crates.io 发布说明

预检记录日期：2026-12-11（Asia/Shanghai）。本轮 npm 认证已就绪，四平台新 CI 与实际上传待完成；crates.io 尚未发布。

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

脚本拒绝覆盖已有平台目录；重复构建使用新的输出目录。每个平台必须在对应 runner 编译并验证，不能改名替代。本次默认用户目录与 set-key 修改后的四平台新 CI 尚待触发；本地 Windows 验证不代表全部发布目标已通过。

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

npm 发布认证已就绪。待此次四平台 CI、产物和最终包检查完成后执行本次上传；当前不声明已发布。上传成功后以干净环境验证：

```powershell
npm i -g boring-moke-cli@0.2.0
bmcli --version
boring-moke-cli --version
bmcli ig generate --prompt "海边的猫" --dry-run --json
```

安装后使用 `bmcli ig config set-key` 隐藏输入，或由安全宿主调用 `config set-key --stdin`。默认文件位于用户配置目录；项目文件须显式 `--env-file`，不自动读取 cwd 的 `.env`。文件缺失时创建模板，已有文件只更新 Key，JSON 不回传密钥。服务真实连通需独立记录，不能以安装成功代替。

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

## 本轮发布预检结果

| 项目 | 实际结果 |
| --- | --- |
| Windows Rust 回归 | 95/95 通过：52 模块、33 CLI、10 MCP |
| Clippy | `-D warnings` 通过 |
| 隐藏输入与配置更新 | 真实 PTY 无回显；默认用户目录、stdin、保留设置及原子更新已覆盖 |
| npm 测试 | 19 通过、0 失败；Windows 跳过 1 项 POSIX 权限检查 |
| 四平台新 CI | 待触发和验证，不声明全平台通过 |
| Cargo 包清单 | 28 个文件，仅含 `.env-sample`，无实际 `.env` |
| npm 最终包清单及安装 smoke | 待按本次变更复核 |
| npm 真实上传 | 认证已就绪，待本次发布 |
| crates.io | 尚未发布 |
| 真实服务或收费媒体调用 | 本轮未执行 |

最终发布完成后补充实际 commit、CI run、注册表版本和安装验证结果。源码双许可和第三方范围见 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。
