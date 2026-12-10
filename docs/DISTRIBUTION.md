# 构建与分发

## 三种安装方式

| 渠道 | 要求 | 当前状态 |
| --- | --- | --- |
| 原生程序 | 匹配 OS / CPU 与系统运行条件 | 本地 Windows 产物；本轮结果待最终记录 |
| npm 薄启动器 | Node.js 22+；不需 Cargo | 准备首次发布，尚未上传 |
| crates.io 源码安装 | Rust/Cargo 与平台链接工具 | 准备首次发布，尚未上传 |

发布成功后：

```powershell
npm i -g boring-moke-cli
npx --yes boring-moke-cli@0.2.0 ig --help
cargo install boring-moke-cli --version 0.2.0 --locked
```

npm 主包用精确版本 0.2.0 的可选依赖选择原生程序，没有 postinstall、运行时下载或 Cargo 编译。主包和匹配平台包由 npm 在安装时获取。省略可选依赖会使平台程序缺失；启动器不会回退下载。

## 本地配置文件

每次运行选择唯一的本地 `.env`，默认在用户配置目录：Windows `%APPDATA%\boring-moke-cli\image-generator\.env`；macOS `$HOME/Library/Application Support/boring-moke-cli/image-generator/.env`；Linux `${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli/image-generator/.env`。不自动读取 cwd 的文件，显式 `--env-file PATH` 相对 cwd。数据目录相对选定文件父目录。

安装后推荐 `bmcli ig config set-key` 隐藏输入；缺失文件自动创建模板，已有文件只更新 Key。自动化用 `--stdin` 安全写单行并关闭输入，不把 Key 放进参数。`config init` 创建空 Key 且拒绝覆盖，JSON 结果不回传密钥。真实 `.env` 和运行数据不发布；仅附 `.env-sample`。MCP 默认用户配置无需额外路径，项目文件须显式指定，不自动迁移。详见 [USAGE.md](USAGE.md)、[MCP.md](MCP.md)。

## 本地构建和平台

```powershell
cargo build --release --locked
cargo test --locked
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
```

标准产物为 `target/release/bmcli[.exe]` 与 `boring-moke-cli[.exe]`。Windows x64 MSVC 本地构建由 `.cargo/config.toml` 启用静态 CRT，避免额外安装相应 VC CRT。系统 DLL 和系统版本要求仍存在。

reqwest 使用 rustls，不依赖系统 OpenSSL；这不代表所有平台完全静态。Linux GNU 仍有 glibc 等系统依赖，不保证全部旧发行版兼容。

从注册表执行 `cargo install` 不读取项目级 `.cargo/config.toml`；本地 `--path` 安装才会查找项目配置。因此预编译 Windows EXE 的静态 CRT 不能直接视为注册表安装保证。需要显式指定时，发布后可执行：

```powershell
cargo install boring-moke-cli --version 0.2.0 --locked --target x86_64-pc-windows-msvc --config 'target.x86_64-pc-windows-msvc.rustflags=["-C","target-feature=+crt-static"]'
```

[Cargo install 配置发现](https://doc.rust-lang.org/cargo/commands/cargo-install.html#configuration-discovery)

## npm 平台包与 CI

| 原生包 | Rust target |
| --- | --- |
| `boring-moke-cli-win32-x64` | `x86_64-pc-windows-msvc` |
| `boring-moke-cli-linux-x64-gnu` | `x86_64-unknown-linux-gnu` |
| `boring-moke-cli-darwin-arm64` | `aarch64-apple-darwin` |
| `boring-moke-cli-darwin-x64` | `x86_64-apple-darwin` |

平台包必须包含真实匹配的二进制。Windows x64 是当前本地构建平台；Linux / macOS 需要 CI 产物和实际测试，不因矩阵已配置就视为通过。Linux musl 和未列出的架构不在当前分发范围。

CI 工作流只测试、构建并上传工件，不配置媒体密钥、不提交媒体任务，也不自动发布注册表或外网 Release。工件应包含公共文档、双许可证和 `.env-sample`，排除本地配置和运行数据。

完整本地源码的 `docs/TESTING.md` 记录实际结果。发布顺序和包检查见 [PUBLISHING.md](PUBLISHING.md)；源码许可和依赖范围见 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。
