# BoringMokeCli

Rust 原生创作工具，提供图片生成、编辑、批量图片、视频和批量视频。AI 应用既可执行终端 CLI，也可通过 `bmcli ig mcp` 连接本机 MCP stdio 服务。`bmcli` 与 `boring-moke-cli` 是等价入口，`ig` 是 `image-generator` 的简写。

项目源码采用 **MIT OR Apache-2.0** 双许可证。参见 [LICENSE-MIT](LICENSE-MIT)、[LICENSE-APACHE](LICENSE-APACHE) 和 [第三方说明](THIRD_PARTY_NOTICES.md)。

## 安装

源码仓库：[boring-moke/cli](https://github.com/boring-moke/cli)。当前可以直接从源码安装：

```powershell
git clone https://github.com/boring-moke/cli.git
cd cli
cargo install --path . --locked
bmcli --version
bmcli ig config init
```

该方式需要本机 Rust 工具链和平台链接工具，会安装 `bmcli`、`boring-moke-cli` 两个命令。原生发行包则可直接运行其中的 EXE。

当前 `0.2.0` 仍在首次公开发布准备，npm 与 crates.io 均尚未上传。发布成功后，Node.js 22+ 用户可执行：

```powershell
npm i -g boring-moke-cli
bmcli --version
npx --yes boring-moke-cli@0.2.0 ig generate --prompt "月光下的橘猫" --dry-run --json
```

npm 主包选择精确版本的平台可选依赖并启动 Rust 二进制，不使用 `postinstall`、运行时下载或用户本机 Cargo 编译。直接运行原生 EXE 不需要 Node.js。Rust 用户可在发布后使用 `cargo install boring-moke-cli --locked`，本地源码安装可用 `cargo install --path . --locked`。

## 本地配置与快速开始

唯一配置来源是本地 `.env`，默认路径为当前工作目录下的 `.env`。仓库提供不含密钥的 [.env-sample](.env-sample)。安装后在项目工作目录运行以下命令；便携发行包用户可将 `bmcli` 替换为 `./bmcli.exe`。初始化命令跨平台创建模板，已存在文件时拒绝覆盖：

```powershell
bmcli ig config init
```

在本机编辑生成的 `.env`，填入自己的 API Key：

```dotenv
BMCLI_BASE_URL=https://api.ccimz.com
BMCLI_API_KEY=
BMCLI_IMAGE_MODEL=gpt-image-2-c
BMCLI_DATA_DIR=.bmcli-data
```

`.env` 仅保存在本地，已被 Git 和发布包排除。不要把实际密钥发到聊天或写入工具参数。数据目录的相对路径以 `.env` 所在目录为基准。

```powershell
bmcli ig config show --json
bmcli ig generate --prompt "月光下的橘猫" --size 1024x1024 --dry-run --json
# 填好密钥并获得创作授权后执行；会使用账户额度
bmcli ig generate --prompt "月光下的橘猫" --size 1024x1024 --request-id cat-demo-001 --json
bmcli ig resume cat-demo-001 --json
```

在其他目录运行或由 AI 客户端启动时，明确指定同一文件：

```powershell
bmcli --env-file D:\projects\BoringMokeCli\.env ig generate --prompt "一只猫" --dry-run --json
```

模板中的服务地址与模型是默认配置，本轮未用真实账户验证其接口、模型权限或媒体效果。

## AI 接入

终端型 agent 使用 `--json` 读取结果、退出码和本地文件路径。每个新创作使用新 ID；断线、超时或下载失败继续使用原 ID。

MCP 客户端推荐配置原生 EXE 绝对路径：

```json
{
  "mcpServers": {
    "boring-moke": {
      "command": "D:\\projects\\BoringMokeCli\\bmcli.exe",
      "args": ["ig", "mcp", "--env-file", "D:\\projects\\BoringMokeCli\\.env"]
    }
  }
}
```

五个工具均要求稳定的 `request_id`。工具结果中的 `artifacts[].path` 是服务所在电脑的文件路径。长任务期间协议请求顺序处理，没有即时协议取消保证。

## 文档与构建

- [完整用法](docs/USAGE.md)：四项配置、全部动作、参数、JSON、恢复与排错。
- [命令规划](docs/COMMANDS.md)：根命令、一级功能、动作和扩展路由。
- [AI 调用](docs/AI-INTEGRATION.md)、[MCP 配置](docs/MCP.md)。
- [架构](docs/ARCHITECTURE.md)、[分发](docs/DISTRIBUTION.md)、[发布](docs/PUBLISHING.md)。
- 完整本地源码中的 `docs/TESTING.md` 记录本轮验证；不随注册表源码包分发。

```powershell
cargo build --release --locked
cargo test --locked
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
```

标准构建产物位于 `target/release/`。Windows x64 MSVC 本地构建启用静态 CRT；注册表安装和其他平台的依赖范围见分发说明。
