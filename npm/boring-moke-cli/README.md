# BoringMokeCli

Rust 原生创作工具的 npm 启动器，支持终端 CLI 和 MCP stdio。[源码与完整文档](https://github.com/boring-moke/cli) · [npm 包](https://www.npmjs.com/package/boring-moke-cli)

0.2.2 提供自动选择最新 GPT Image 数字版本、固定请求型号恢复和 HTTP 404 诊断，并保留首次引导、分层配置、Native Device Flow和SQLite维护。

## 安装和引导

需要 Node.js 22+：

```sh
npm install -g boring-moke-cli@0.2.2 --include=optional
bmcli
```

TTY 终端首次运行根命令或 `bmcli ig` 且没有动作时，配置或数据缺失会进入引导，选择 env/data 两根；也可显式 `bmcli setup` 或 `bmcli ig config setup`。已有配置不覆盖。非 TTY、JSON、MCP、帮助、版本和 dry-run 不自动交互，缺配置时返回 `nextCommand`。

## 配置

全局 `appHome/.env` 保存 env/data 根与公开登录参数。appHome 为 Windows `%APPDATA%\boring-moke-cli`、macOS `$HOME/Library/Application Support/boring-moke-cli`、Linux `${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli`。

```sh
bmcli config show --json
bmcli ig config set-key
bmcli ig generate --prompt "海边的猫" --dry-run --json
```

功能文件 `envRoot/image-generator/.env` 支持 Key、地址、模型与可空的数据目录。动作文件 `envRoot/image-generator/<operation>/.env` 只覆盖前三项，不允许数据目录。Key 隐藏输入，也可用 `config set-key --stdin` 从安全宿主单行写入，不进 argv 或 JSON。

默认 `BMCLI_IMAGE_MODEL=auto` 在新图片/编辑/图片批次提交前读取服务模型列表，选定具体名称并保存；批次共用该名称。恢复原ID沿用保存型号，不查询最新列表；dry-run不联网，视频仍显式指定model。

已有 `.env` 若明确固定 `gpt-image-2-c`，启用自动模式需手动改为 `BMCLI_IMAGE_MODEL=auto`。已有自定义型号保持原样，不会自动迁移。HTTP 404可用 `bmcli ig doctor --check-api --json` 核对配置与模型列表；不要盲目换ID重提。

显式 `--env-file PATH` 保持独立单文件模式，不合并层级。已有真实配置不自动迁移，后续使用自定义文件继续传路径。实际配置、数据库、备份和媒体日志不进入 npm 包。

## 云端与数据库

```sh
bmcli auth login
bmcli auth status --json
bmcli auth refresh
bmcli auth logout
bmcli db check --json
```

Native Device Flow 使用公开 Client ID，无 App Secret。会话在全局 `dataRoot/bmcli.sqlite3`，独立于媒体 `--data-dir`。两个资源分别取得与验证 audience 对应的 token。数据库提供检查、迁移、备份、修复、恢复与显式清空；损坏不会被清空后伪称修复。

## MCP

固定版本MCP配置：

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

默认用户布局无需传 Key 或路径；显式单文件可追加 `--env-file`。Windows 部分客户端需 `npx.cmd` 或原生 EXE 绝对路径。

五工具为 `generate_images`、`edit_images`、`generate_images_batch`、`generate_video`、`generate_videos`，全部必填稳定 `request_id`。text 为结果 JSON，部分失败仍保留成功项，本地路径不自动上传附件。协议顺序处理，没有即时取消保证。

## 运行与恢复

npm 精确选择同版本平台包，没有 postinstall、运行时下载或 Cargo 编译。平台目标为 Windows x64、Linux x64 GNU、macOS arm64/x64；各平台需要匹配OS、CPU和系统ABI。独立原生程序无需 Node.js，源码构建需 Rust 1.89+。

终端 AI 用参数数组、`--json` 和稳定 ID；断线或下载失败按原 ID、参数和数据位置恢复，POST 结果未知不自动换 ID。真实媒体操作使用额度，本地中断不保证远端取消或退款。

退出码：0 完整成功、1 运行失败、2 参数错误、3 部分或保存失败、130 中断。启动器失败可能仅有 stderr，无 stdout JSON。

MIT OR Apache-2.0 双许可；服务账户、权限和计费另遵其条款。
