# BoringMokeCli

Rust 原生创作工具，提供图片、视频、终端 CLI 与 MCP stdio。[源码](https://github.com/boring-moke/cli) · [npm](https://www.npmjs.com/package/boring-moke-cli)

**0.2.2 为发布候选：本地验证已通过，新的多平台 CI 与 npm 发布/注册表安装尚未完成。当前已发布正式版仍为 0.2.1；下列固定 0.2.2 的命令用于该版发布后。** 实际证据和历史版本见 完整源码中的 `docs/TESTING.md` 与 [PUBLISHING](docs/PUBLISHING.md)。

0.2.2 默认使用 `BMCLI_IMAGE_MODEL=auto`，从服务模型列表选择最新 GPT Image 数字版本，并将具体型号固定到请求记录；同 ID 重跑与恢复不会因服务更新换型号。新增 404 的方法、路径和安全错误标识诊断。

## 安装与首次使用

npm 启动器需要 Node.js 22+。安装0.2.2：

```sh
npm install -g boring-moke-cli@0.2.2 --include=optional
bmcli
```

终端中首次运行 `bmcli` 或 `bmcli ig` 且没有动作时，配置或数据缺失会启动引导，选择 env/data 两个根目录。也可显式 `bmcli setup` 或 `bmcli ig config setup`。已有配置不覆盖。

源码构建需 Rust 1.89+，原生发行程序运行无需 Rust。

## 全局目录与媒体配置

全局文件为用户 `appHome/.env`，默认 envRoot / dataRoot 为 `appHome/env`、`appHome/data`。`appHome` 在 Windows 为 `%APPDATA%\boring-moke-cli`，macOS 为 `$HOME/Library/Application Support/boring-moke-cli`，Linux 为 `${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli`。

```sh
bmcli config show --json
bmcli ig config set-key
bmcli ig config show --json
bmcli ig generate --prompt "海边的猫" --dry-run --json
```

功能配置在 `envRoot/image-generator/.env`，动作可在 `envRoot/image-generator/<operation>/.env` 覆盖 Key、服务地址和模型。二级动作禁止覆盖数据目录；请求索引在功能级共享，输出按动作分目录。真实 `.env` 和会话数据库不进入发布包。

`config set-key` 隐藏输入，自动化用单行 `--stdin`，Key 不进 argv 或结果 JSON。显式 `--env-file PATH` 仍为独立单文件模式，不合并层级；自定义文件需后续继续传路径，不使用额外指针。详见 [配置与目录](docs/CONFIGURATION.md)。

已有配置若明确写着 `gpt-image-2-c`，且希望跟随服务最新版本，可手动改为 `BMCLI_IMAGE_MODEL=auto`。默认更新不会覆盖已有显式值，更不会自动改动自定义型号。新配置只影响新任务；原请求仍恢复其固定型号。404排查先运行 `bmcli ig doctor --check-api --json`，核对接口和账户模型后再决定是否新建创作。

## 云端登录与数据库

```sh
bmcli auth login
bmcli auth status --json
bmcli auth refresh
bmcli auth logout
bmcli db status --json
bmcli db check --json
```

Native 公共客户端没有 App Secret。公开 Logto 参数在全局文件，会话在 `dataRoot/bmcli.sqlite3`。两个 resource 各自验证 token audience，不能复用同一 access token。登录与数据库的历史验收单独记录；实际logout与受保护业务API未调用，见 [AUTH.md](docs/AUTH.md)、[DATABASE.md](docs/DATABASE.md)。

## AI 与 MCP

非 TTY、JSON、MCP、帮助、版本和 dry-run 不自动进入向导；缺配置时提供可操作提示和 `nextCommand`。终端 agent 使用 `--json`、稳定 `request_id` 与退出码恢复任务。

MCP固定版本配置：

```json
{
  "mcpServers": {
    "boring-moke": {
      "command": "npx",
      "args": ["--yes", "--package", "boring-moke-cli@0.2.2", "bmcli", "ig", "mcp"]
    }
  }
}
```

默认按功能和动作加载配置；客户端无需填写 Key。显式项目单文件可追加 `--env-file`。五工具不变，输出文件属于服务所在电脑。长调用顺序处理，没有即时取消保证。更多见 [MCP](docs/MCP.md) 与 [AI 调用](docs/AI-INTEGRATION.md)。

## 文档与许可

- [使用手册](docs/USAGE.md)、[命令规划](docs/COMMANDS.md)、[架构](docs/ARCHITECTURE.md)。
- [分发](docs/DISTRIBUTION.md)、[发布记录](docs/PUBLISHING.md)。
- 完整源码的 `docs/TESTING.md` 区分0.2.2本地验证与历史0.2.1/0.2.0正式验收。
- crates.io、GitHub Releases、winget、Homebrew 尚未发布或上架。

MIT OR Apache-2.0 双许可，见 [LICENSE-MIT](LICENSE-MIT)、[LICENSE-APACHE](LICENSE-APACHE) 和 [第三方范围](THIRD_PARTY_NOTICES.md)。媒体服务模板及模型未因工具安装而视为真实联调通过。
