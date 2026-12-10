# BoringMokeCli

Rust 原生创作工具，提供图片生成、编辑、批量图片、视频和批量视频。终端 AI 可调用 CLI，MCP 客户端可启动本机 stdio 服务。`bmcli` 与 `boring-moke-cli` 等价，`ig` 是 `image-generator` 的简写。

[源码与完整文档](https://github.com/boring-moke/cli) · [npm 包](https://www.npmjs.com/package/boring-moke-cli)

## 安装与配置

npm 为主要安装入口，需要 Node.js 22+。本轮 `0.2.0` 正在首次发布流程中，最终上传和平台结果以发布记录为准：

```sh
npm install -g boring-moke-cli@0.2.0 --include=optional
bmcli --version
bmcli ig config set-key
bmcli ig generate --prompt "海边的猫" --dry-run --json
```

`config set-key` 在本机终端隐藏输入 API Key。文件不存在时自动创建默认模板；存在时只更新 Key，保留服务地址、模型和数据设置。命令参数及 JSON 结果均不包含密钥。

默认配置是用户配置目录中的单个 `.env`，与当前工作目录无关：

| 系统 | 默认文件 |
| --- | --- |
| Windows | `%APPDATA%\boring-moke-cli\image-generator\.env` |
| macOS | `$HOME/Library/Application Support/boring-moke-cli/image-generator/.env` |
| Linux | `${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli/image-generator/.env` |

默认模板为：

```dotenv
BMCLI_BASE_URL=https://api.ccimz.com
BMCLI_API_KEY=
BMCLI_IMAGE_MODEL=gpt-image-2-c
BMCLI_DATA_DIR=.bmcli-data
```

实际 `.env` 只保存在本机，不进入 Git 或发布包。`BMCLI_DATA_DIR` 的相对值基于选定文件的父目录。模板服务和模型的实际权限、兼容性与效果本轮未真实验证。

`bmcli ig config init` 仍可创建空 Key 模板，已存在时拒绝覆盖；`config show --json` 查看脱敏设置。自动化可调用 `config set-key --stdin --json`，由宿主通过 stdin 安全写入一行 Key 并关闭输入，不把 Key 放进 argv 或聊天。

已有项目文件需要显式选择，不自动读取或迁移当前目录的 `.env`：

```powershell
bmcli --env-file D:\projects\BoringMokeCli\.env ig config show --json
bmcli --env-file D:\projects\BoringMokeCli\.env ig config set-key
```

## CLI 与 MCP

一次性固定版本调用：

```sh
npx --yes boring-moke-cli@0.2.0 ig generate --prompt "月光下的橘猫" --dry-run --json
bmcli ig generate --prompt "月光下的橘猫" --request-id cat-001 --json
bmcli ig resume cat-001 --json
```

真实生成使用账户额度。每个新创作使用新 ID，断线、超时或下载失败继续使用原 ID 与参数。

MCP 使用默认用户配置时不需要 `--env-file`：

```json
{
  "mcpServers": {
    "boring-moke": {
      "command": "npx",
      "args": ["--yes", "--package", "boring-moke-cli@0.2.0", "bmcli", "ig", "mcp"]
    }
  }
}
```

Windows 客户端如不识别 npm shim，可使用 `npx.cmd` 或原生 EXE 绝对路径。`--env-file` 仍可在 MCP 的 `args` 中显式指定项目文件。五工具均需稳定的 `request_id`；结果 `artifacts[].path` 是服务所在电脑的路径。长任务期间消息顺序处理，没有即时取消保证。

## 其他安装方式与文档

npm 主包通过精确版本的平台可选依赖启动 Rust 程序，没有 postinstall、运行时下载或用户本机 Cargo 编译。直接运行原生发行程序无需 Node.js。

crates.io 尚未发布；当前可从 [源码仓库](https://github.com/boring-moke/cli) 使用 `cargo install --path . --locked` 安装，需要 Rust 与平台链接工具。标准构建命令为 `cargo build --release --locked`，产物位于 `target/release/`。

- [完整用法](docs/USAGE.md)、[命令规划](docs/COMMANDS.md)。
- [AI 调用](docs/AI-INTEGRATION.md)、[MCP 配置](docs/MCP.md)。
- [架构](docs/ARCHITECTURE.md)、[分发](docs/DISTRIBUTION.md)、[发布](docs/PUBLISHING.md)。
- 完整本地源码中的 `docs/TESTING.md` 记录实际测试与发布状态。

项目源码采用 **MIT OR Apache-2.0** 双许可证，参见 [LICENSE-MIT](LICENSE-MIT)、[LICENSE-APACHE](LICENSE-APACHE) 和 [第三方说明](THIRD_PARTY_NOTICES.md)。服务账户与第三方依赖遵循各自条款。
