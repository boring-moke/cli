# 0.2.2 构建与分发

npm启动器需要Node.js22+，原生程序运行不需Rust或Node.js；源码构建需Rust1.89+及平台链接工具。发布状态集中记录于 [README](../README.md)，实际测试范围见完整源码中的docs/TESTING.md。

```sh
npm install -g boring-moke-cli@0.2.2 --include=optional
npx --yes boring-moke-cli@0.2.2 ig --help
```

主包精确匹配同版本平台可选依赖，没有postinstall、运行时下载或用户本机Cargo编译。不要省略optional依赖。每个新版本独立验证四目标与注册表安装，不继承0.2.1结果。

| 平台包 | target |
| --- | --- |
| boring-moke-cli-win32-x64 | x86_64-pc-windows-msvc |
| boring-moke-cli-linux-x64-gnu | x86_64-unknown-linux-gnu |
| boring-moke-cli-darwin-arm64 | aarch64-apple-darwin |
| boring-moke-cli-darwin-x64 | x86_64-apple-darwin |

musl与未列架构不在范围。GNU程序仍有glibc等ABI要求，不保证兼容全部旧发行版。Windows本地MSVC构建启用静态CRT，但仍依赖系统DLL；不宣称所有平台完全静态。reqwest使用rustls，不需系统OpenSSL。

```sh
cargo build --release --locked
cargo test --locked
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
```

标准产物在target/release。注册表cargo install不读取项目级.cargo/config.toml，不能继承本地静态CRT保证。crates.io、GitHub Releases、winget、Homebrew尚未发布或上架。

实际.env、SQLite、备份、令牌和媒体日志不打包；只发布无秘密模板与公共文档。env/data根、功能动作覆盖和单文件模式见 [CONFIGURATION.md](CONFIGURATION.md)，云会话与数据库维护见 [AUTH.md](AUTH.md)、[DATABASE.md](DATABASE.md)。

0.2.2自动模型与404修复不改变Native登录和存储边界。已有显式模型不会自动替换，升级后需采用auto的旧默认用户按配置文档手动修改。旧ID恢复仍使用原型号。
