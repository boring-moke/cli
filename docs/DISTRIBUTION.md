# 0.2.1 构建与分发

**0.2.1本地与四平台CI通过；npm五包发布、注册表核对和真实在线安装验收均已通过。** npm0.2.0主包和四个平台包已完成发布、SRI与真实在线安装验收；它们不包含本版新增能力。crates.io、GitHub Releases、winget、Homebrew尚未发布或上架。

## 安装方式

| 渠道 | 要求 | 0.2.1状态 |
| --- | --- | --- |
| npm薄启动器 | Node.js22+，无需Cargo | 0.2.1已发布，registry元数据、tarball/SRI及真实在线安装通过 |
| 原生二进制 | 匹配OS/CPU与系统条件，无需Rust或Node.js | 四目标产物审计通过，Windows离线安装smoke通过 |
| 源码构建/本地Cargo安装 | Rust1.89+及平台链接工具 | 本地与四目标CI编译通过；MSRV为源码声明 |
| crates.io源码安装 | Rust/Cargo与平台链接工具 | 尚未发布 |

npm安装：

```sh
npm install -g boring-moke-cli@0.2.1 --include=optional
npx --yes boring-moke-cli@0.2.1 ig --help
```

npm latest为0.2.1；0.2.0仍可固定版本安装，以复现旧版。

npm主包精确匹配同版本平台可选依赖，不使用postinstall、运行时下载或用户本机Cargo编译。安装时由npm获取平台程序，省略optional会使程序缺失。

## 编译与平台

```sh
cargo build --release --locked
cargo test --locked
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
```

MSRV升为Rust1.89。标准输出为target/release/bmcli[.exe]和boring-moke-cli[.exe]。Rust是源码构建要求，原生程序的使用者无需安装Rust。

Windows x64 MSVC本地构建启用静态CRT；系统DLL要求仍存在。reqwest使用rustls，不依赖系统OpenSSL，但不代表所有OS完全静态。GNU/glibc程序仍有系统ABI要求。

Cargo从注册表安装不读取项目级.cargo/config.toml；因此本地或预编译EXE的静态CRT不能当作注册表安装保证。crates.io将来发布后，需显式配置target/rustflags时按 [Cargo配置发现](https://doc.rust-lang.org/cargo/commands/cargo-install.html#configuration-discovery) 处理。

| 平台包 | target |
| --- | --- |
| boring-moke-cli-win32-x64 | x86_64-pc-windows-msvc |
| boring-moke-cli-linux-x64-gnu | x86_64-unknown-linux-gnu |
| boring-moke-cli-darwin-arm64 | aarch64-apple-darwin |
| boring-moke-cli-darwin-x64 | x86_64-apple-darwin |

0.2.1四目标已独立构建并测试，CI48643095574/head3280797全部成功；五tgz的架构、SHA和POSIX模式审计及Windows离线安装通过。musl和未列架构不在范围。

## 本地状态与包范围

全局appHome/.env记录env/data根及公开Logto参数，媒体配置逐层覆盖，会话位于dataRoot/bmcli.sqlite3。功能媒体--data-dir不改变全局会话库。显式--env-file为独立单文件模式。

真实.env、SQLite数据库、备份、令牌、任务日志与媒体不进入源码、npm或二进制分发。只发布无秘密模板、公共文档和许可证。

TTY初次缺配置/数据可引导；非TTY/JSON/MCP/帮助/版本/dry-run不自动交互。MCP默认保留层级；独立文件需显式传入。详见 [配置](CONFIGURATION.md)、[数据库](DATABASE.md)、[MCP](MCP.md)。

CI只构建、测试和上传工件，实际发布另行执行。0.2.0正式验收见 [PUBLISHING.md](PUBLISHING.md)，0.2.1完整发布验收与历史事实在完整源码docs/TESTING.md中分开记录。
