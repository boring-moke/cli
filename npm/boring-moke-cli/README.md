# BoringMokeCli

Rust 原生创作工具的 npm 启动器，支持终端 CLI 和 MCP stdio。主包选择匹配平台的可选依赖并运行原生程序。需要 Node.js 22+；不使用 postinstall、运行时下载或本机 Cargo 编译。

## 安装

当前 0.2.0 尚未上传 npm，以下命令在正式发布后使用：

```sh
npm install -g boring-moke-cli@0.2.0 --include=optional
bmcli --version
bmcli ig --help
npx --yes boring-moke-cli@0.2.0 ig generate --prompt "海边的猫" --dry-run --json
```

`bmcli` 与 `boring-moke-cli` 等价，`ig` 为 `image-generator` 简写。也可直接使用独立原生发行包，无需 Node.js。

## 本地 .env

唯一配置来源为本地 `.env`，默认当前工作目录，也可通过 `--env-file PATH` 选择。初始化跨平台创建空 Key 模板并拒绝覆盖：

```sh
bmcli ig config init
bmcli ig config show --json
```

在本机编辑模板：

```dotenv
BMCLI_BASE_URL=https://api.ccimz.com
BMCLI_API_KEY=
BMCLI_IMAGE_MODEL=gpt-image-2-c
BMCLI_DATA_DIR=.bmcli-data
```

数据相对 `.env` 所在目录。实际文件仅本地保存，发布包不包含密钥。默认服务与模型本轮尚未真实验证。

```sh
bmcli --env-file /absolute/project/.env ig generate --prompt "海边的猫" --request-id cat-001 --json
bmcli --env-file /absolute/project/.env ig resume cat-001 --json
```

真实生成使用账户额度。终端 AI 应以参数数组传入提示词，长文本可用 `--prompt-file`。`--json` 输出结果到 stdout、提示到 stderr；启动器失败可能没有 stdout JSON。新创作用新 ID，恢复同一任务保持 ID、参数、配置文件和数据目录。

## MCP

Windows 示例使用本地配置的绝对路径：

```json
{
  "mcpServers": {
    "boring-moke": {
      "command": "bmcli",
      "args": ["ig", "mcp", "--env-file", "D:\\projects\\BoringMokeCli\\.env"]
    }
  }
}
```

发布后也可用 `npx --yes --package boring-moke-cli@0.2.0 bmcli ig mcp --env-file PATH`。Windows 客户端若不识别 npm shim，推荐直接指定原生 EXE 的绝对路径。客户端配置不要填写 Key，服务从选定本地文件读取并把绝对路径传给子 CLI。

五工具为 `generate_images`、`edit_images`、`generate_images_batch`、`generate_video`、`generate_videos`，全部必填稳定 `request_id`。参考图使用同机绝对路径或 HTTPS URL。工具 text 为结果 JSON，非零执行结果标记 `isError`，保留成功条目。本地路径不是自动上传附件。

协议一行一条 JSON-RPC，stdout 专用于协议，stderr 为日志。服务顺序处理，长任务期间后续请求和通知排队，没有即时取消保证。断线后复用原 ID 和参数，不能因本地停止而假定远端取消或退款。

## 平台与安装行为

| 平台 | 原生包 |
| --- | --- |
| Windows x64 | `boring-moke-cli-win32-x64` |
| Linux x64 GNU/glibc | `boring-moke-cli-linux-x64-gnu` |
| macOS arm64 | `boring-moke-cli-darwin-arm64` |
| macOS x64 | `boring-moke-cli-darwin-x64` |

版本精确为 0.2.0。Windows 为本地构建平台；其他平台待对应 CI 产物及测试，不宣称已全部就绪。Linux musl 和未列架构不在当前范围，GNU 产物仍有系统 ABI 要求。

缺少平台包时用 `--include=optional` 重新安装；不要省略可选依赖。启动器核对版本和二进制，不回退下载或修改执行权限。实际 `.env`、任务记录和媒体不包含在 npm 包。

## 许可证

MIT OR Apache-2.0 双许可证。服务账户、权限、计费和内容规则由实际服务条款决定。
