# BoringMokeCli

Rust 原生创作工具，支持终端 CLI 和 MCP stdio。npm 启动器选择匹配平台的预编译程序，不执行 Cargo 编译。

[源码与完整文档](https://github.com/boring-moke/cli) · [npm 包](https://www.npmjs.com/package/boring-moke-cli)

## 安装与快速开始

需要 Node.js 22+：

```sh
npm install -g boring-moke-cli@0.2.0 --include=optional
bmcli --version
bmcli ig config set-key
bmcli ig generate --prompt "海边的猫" --dry-run --json
```

`config set-key` 在本机终端隐藏输入 Key，文件不存在时自动创建默认模板。存在时只更新 Key，保留其他配置；结果不回显密钥。`bmcli` 与 `boring-moke-cli` 等价，`ig` 为 `image-generator` 简写。

```sh
npx --yes boring-moke-cli@0.2.0 ig generate --prompt "海边的猫" --dry-run --json
```

## 用户配置

唯一配置文件为用户目录中的单个 `.env`：

| 系统 | 默认文件 |
| --- | --- |
| Windows | `%APPDATA%\boring-moke-cli\image-generator\.env` |
| macOS | `$HOME/Library/Application Support/boring-moke-cli/image-generator/.env` |
| Linux | `${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli/image-generator/.env` |

程序不自动读取当前工作目录的 `.env`。默认模板：

```dotenv
BMCLI_BASE_URL=https://api.ccimz.com
BMCLI_API_KEY=
BMCLI_IMAGE_MODEL=gpt-image-2-c
BMCLI_DATA_DIR=.bmcli-data
```

`BMCLI_DATA_DIR` 相对选定文件的父目录。`config init` 创建空 Key 模板且拒绝覆盖，`config show --json` 输出脱敏设置。自动化使用 `config set-key --stdin --json`，由安全宿主写入一行 Key 后关闭 stdin，不把 Key 放进参数或聊天。

使用已有项目文件时明确指定；程序不自动迁移真实密钥：

```sh
bmcli --env-file /absolute/project/.env ig config set-key
bmcli --env-file /absolute/project/.env ig generate --prompt "海边的猫" --request-id cat-001 --json
bmcli --env-file /absolute/project/.env ig resume cat-001 --json
```

实际文件不进入发布包。服务权限、计费、模型与参数兼容性由实际账户决定。

## MCP 接入

使用默认用户配置，无需给客户端填写 Key 或配置路径：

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

全局安装后可用 `command: "bmcli"`、`args: ["ig","mcp"]`。Windows 部分客户端需要 `npx.cmd` 或 `cmd /c`，也可指定原生 EXE 绝对路径。使用项目文件时，在 args 追加 `["--env-file","本机项目文件的绝对路径"]`。

五工具为 `generate_images`、`edit_images`、`generate_images_batch`、`generate_video`、`generate_videos`，全部必填稳定的 `request_id`。参考图使用同机绝对路径或 HTTPS URL。服务将选定配置的绝对路径传给子 CLI。

工具 text 为结果 JSON，非零执行结果标记 `isError` 并保留成功条目。`artifacts[].path` 是服务所在电脑的本地文件，不自动上传附件。stdout 专用于逐行 JSON-RPC，stderr 为日志。长任务期间协议顺序处理，没有即时取消保证。

## 终端 AI 与恢复

使用参数数组传入提示词，长文本可用 `--prompt-file`。`--json` 将原生结果写 stdout、提示写 stderr；启动器失败可能只有 stderr 和退出码 1。

退出码：0 完整成功、1 运行失败或全部失败、2 参数错误、3 部分任务或保存失败、130 本地中断。真实生成会使用额度。同一任务恢复保持原 ID、参数和选定配置；POST 结果未知先核对服务状态，不能盲目换 ID 重提。本地停止不代表远端取消或退款。

## 平台与安装行为

| 平台 | 原生包 |
| --- | --- |
| Windows x64 | `boring-moke-cli-win32-x64` |
| Linux x64 GNU/glibc | `boring-moke-cli-linux-x64-gnu` |
| macOS arm64 | `boring-moke-cli-darwin-arm64` |
| macOS x64 | `boring-moke-cli-darwin-x64` |

主包和平台包精确版本为 0.2.0。Linux musl 和未列架构不在范围，GNU 程序仍受系统 ABI 约束。

没有 postinstall、运行时下载或 Cargo 编译；npm 在安装时取得平台可选依赖。不要使用 `--omit=optional`，缺少平台包时以 `--include=optional` 重新安装。启动器核对版本和程序，不回退下载或修改执行权限。独立原生程序无需 Node.js。

## 许可证

MIT OR Apache-2.0 双许可证。服务账户、模型权限、计费和内容规则遵循服务条款。
