# 发布与验收记录

## 0.2.2：发布候选

默认auto从服务实际模型列表选择最新GPT Image数字版本，具体型号写入任务记录，同ID恢复保持型号；HTTP404增加安全诊断。已有显式模型不自动改动，旧gpt-image-2-c用户需采用auto时手动修改。

0.2.2 本地 Windows Rust 189 项通过（134 模块、44 CLI、11 MCP），npm 20 通过、1 跳过，fmt、Clippy 与 release 构建通过。自动模型实现此前已通过隔离 npm 安装 smoke、一次已授权的 Dragon PNG 生成，以及阻断网络后的缓存恢复；本轮没有新增收费调用。

0.2.2的新多平台CI、五包发布及真实注册表安装尚未完成。以下0.2.1/0.2.0记录保留原始版本与CI事实，不作为0.2.2发布通过证据。

## 0.2.1：五包发布与注册表安装验收通过

当前源码版本0.2.1，MSRV为Rust1.89。[CI48643095574](https://github.com/boring-moke/cli/actions/runs/48643095574) 对应 [3280797](https://github.com/boring-moke/cli/commit/3280797)，Windows/Linux/macOS arm64/macOS x64全部测试、release构建和打包成功。

Windows Rust165通过，三个Unix目标各173通过；npm Windows20通过1跳过，Unix各15通过6跳过。五tgz审计通过：主包7文件，原生包各5文件，架构/SHA-256/POSIX模式及.env/数据库排除正确。Windows CI产物离线安装后的配置层级、异cwd、动作输出、MCP、隔离认证状态和SQLite迁移/check smoke通过。

真实用户Device Flow登录及两个resource往返刷新验签/audience验证成功，RT轮换持久化；SQLite实际用户库schema2、integrity ok。未执行真实logout、受保护业务API或媒体收费调用。

**npm主包与四个平台包0.2.1全部发布成功，发布账户rytesa，latest为0.2.1。** 五包公开元数据、真实tarball GET、SRI与SHA-256均匹配审计后的CI产物。全新prefix/cache从官方registry安装成功（增加主包与匹配平台包2项），双入口版本及配置层级、异cwd、动作输出、MCP五工具、隔离未登录状态和SQLite v2迁移/check smoke均通过。

用户全局npm安装也已成功，显式bmcli.cmd和boring-moke-cli.cmd均为0.2.1，npm全局列表确认一致。原有Cargo原生0.2.1保持PATH优先且已验证；新npm入口的auth status确认原有认证会话保留，未打印令牌或身份信息。npmREADME及已上传tgz保持冻结。

### 维护者直接发布与手动认证

本次使用 npm 12.2.3 直接发布，由账户本人通过链接验证。对审计后的新版本 tgz，在具备 TTY 的终端使用：

```sh
npm publish ./audited-package.tgz --access public --otp= --auth-type=web --browser=false
```

`--otp=` 是显式空值，`--auth-type=web` 选择手动链接认证，`--browser=false` 禁止自动启动浏览器。按 npm 提示由本人完成认证；仓库与发布产物不保存实际认证链接、OTP 或令牌。已发布的版本不重复上传。

## 0.2.0：实际发布与验收记录


记录日期：2026-12-11（Asia/Shanghai）。npm 主包和四个平台包 **0.2.0 已实际发布**，发布账户为 `rytesa`。crates.io 尚未发布；GitHub Releases、winget、Homebrew 尚未上架。

### 已发布包

- [boring-moke-cli](https://www.npmjs.com/package/boring-moke-cli)
- [boring-moke-cli-win32-x64](https://www.npmjs.com/package/boring-moke-cli-win32-x64)
- [boring-moke-cli-linux-x64-gnu](https://www.npmjs.com/package/boring-moke-cli-linux-x64-gnu)
- [boring-moke-cli-darwin-arm64](https://www.npmjs.com/package/boring-moke-cli-darwin-arm64)
- [boring-moke-cli-darwin-x64](https://www.npmjs.com/package/boring-moke-cli-darwin-x64)

五包均取得 `+ 包名@0.2.0` 上传成功回执。主包需要 Node.js 22+，通过精确 0.2.0 可选依赖启动对应 Rust 二进制；没有 postinstall、运行时下载或用户本机 Cargo 编译。

```sh
npm install -g boring-moke-cli@0.2.0 --include=optional
bmcli --version
bmcli ig config set-key
npx --yes boring-moke-cli@0.2.0 ig generate --prompt "海边的猫" --dry-run --json
```

五包公开版本元数据及发布账户 rytesa 已核对，SRI 均匹配 CI tarball；四个平台二进制 tgz 均返回 HTTP 200。真实注册表在线安装在全新 global prefix 和 cache 下启用 --ignore-scripts --include=optional，CLI、双入口、配置、stdin Key、dry-run 与 MCP 五工具 smoke 全部通过。

### 源码与 CI 证据

源码仓库为 [boring-moke/cli](https://github.com/boring-moke/cli)，本次源码提交为 [ee0a351](https://github.com/boring-moke/cli/commit/ee0a351)。

[运行 48630441886](https://github.com/boring-moke/cli/actions/runs/48630441886) 的 Windows、Linux 和 macOS Intel 任务全部成功。该次 macOS ARM 任务排队约 15 分钟后因 GitHub 容量被取消，不计为测试失败。

仅修改工作流以支持单独 ARM 重试的 [e1ad2bd](https://github.com/boring-moke/cli/commit/e1ad2bd) 在 [运行 48632646551](https://github.com/boring-moke/cli/actions/runs/48632646551) 的 macOS 26 ARM 任务全部成功。`src/`、`Cargo.toml`、`Cargo.lock` 和 npm 源码树与 ee0a351 一致；重试改变运行调度，未改变所发布功能代码。

### 包审计与安装记录

| 项目 | 已确认结果 |
| --- | --- |
| CI 目标 | Windows x64、Linux x64 GNU、macOS x64、macOS arm64 全部成功 |
| 五个 npm tgz | 审计通过：主包 7 文件、每个平台包 5 文件 |
| 二进制 | PE / ELF / Mach-O 目标与 SHA-256 核对通过，POSIX 执行模式 0755 |
| 配置排除 | 只有空 Key 的 `.env-sample`，无实际 `.env` 或用户 Key |
| Windows CI tgz 离线安装 | global prefix + ignore-scripts 安装成功 |
| 离线 smoke | 两个入口、config init、stdin Key、dry-run、MCP 五工具通过 |
| npm 真实上传 | 五包 0.2.0 上传成功 |
| 注册表 SRI / 在线安装 smoke | 通过：五包 SRI 匹配、四个二进制 tgz HTTP 200；全新 prefix/cache 的真实安装及全部 smoke 通过 |
| crates.io | 尚未发布 |
| 媒体服务只读或收费调用 | 本轮未执行 |

各平台测试数量及配置验收见完整本地源码的 `docs/TESTING.md`。安装和协议测试不证明模板服务的媒体兼容性、账户权限或生成效果。

### 配置与发布边界

默认配置为用户配置目录中的单个 `.env`。`config set-key` 隐藏输入，自动化用 `--stdin`；文件缺失时创建默认模板，存在时只更新 Key，JSON 不回传密钥。项目文件显式使用 `--env-file`，不自动读取 cwd 的文件。

实际配置、任务、媒体和运行日志不进入发布包。源码采用 MIT OR Apache-2.0；第三方和服务条款见 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。

### 维护者后续发布

0.2.0 已上传，不重复上传同版本。下一次 npm 发布前先更新版本与精确平台依赖，再用对应平台真实构建生成包。平台包先上传，主包最后上传。

```powershell
node npm/build-platform-package.mjs --target x86_64-pc-windows-msvc --binary target/release/bmcli.exe --output-dir npm/platform-packages
node --test npm/tests/*.test.cjs
npm pack ./npm/platform-packages/boring-moke-cli-win32-x64 --dry-run --json
npm pack ./npm/boring-moke-cli --dry-run --json
```

其他目标使用对应 runner 的真实程序。脚本拒绝覆盖已存在的平台目录，重复构建选择新的输出位置。维护者在本人终端登录并发布，不把凭证写进源码或聊天。

crates.io 仍可另行准备首次发布：

```powershell
cargo package --list --locked
cargo publish --dry-run --locked
# 本机完成注册表登录和包审查后，才执行实际上传
cargo publish --locked --registry crates-io
```

Cargo dry-run 打包、解包并编译但不上传；实际 `.env` 必须排除。[Cargo 发布指南](https://doc.rust-lang.org/cargo/reference/publishing.html)

当前不能将 `cargo install boring-moke-cli --version 0.2.0 --locked` 当作已上架命令。源码安装可使用 `cargo install --path . --locked`。注册表安装的静态 CRT 边界见 [DISTRIBUTION.md](DISTRIBUTION.md)。工作流只构建和上传工件，真实 npm 发布由维护者另行执行。
