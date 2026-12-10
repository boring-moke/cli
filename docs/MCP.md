# MCP stdio 接入

`bmcli ig mcp` 提供五项媒体工具。stdio 使用逐行 JSON-RPC，stdout 为协议消息、stderr 为日志。启动后等待客户端消息属于正常行为。

## 先设置默认用户 Key

在本机终端执行：

```sh
bmcli ig config set-key
bmcli ig config show --json
```

输入隐藏，结果不回显 Key。文件不存在时自动创建默认模板。默认位置：

| 系统 | 文件 |
| --- | --- |
| Windows | `%APPDATA%\boring-moke-cli\image-generator\.env` |
| macOS | `$HOME/Library/Application Support/boring-moke-cli/image-generator/.env` |
| Linux | `${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli/image-generator/.env` |

使用同一系统用户启动的客户端可以共享该文件，不受当前工作目录影响。自动化可通过 `config set-key --stdin` 写入单行 Key；不要把 Key 放在命令参数或客户端配置中。

## 推荐配置

npm 固定版本配置：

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

npm 需要 Node.js 22+；本轮安装及上传状态以最终发布记录为准。已全局安装时，可使用 `command: "bmcli"`、`args: ["ig","mcp"]`。Windows 部分客户端要求 `npx.cmd` 或 `cmd /c`，也可指定原生程序绝对路径：

```json
{
  "mcpServers": {
    "boring-moke": {
      "command": "D:\\projects\\BoringMokeCli\\bmcli.exe",
      "args": ["ig", "mcp"]
    }
  }
}
```

## 可选项目配置

程序不自动读取 cwd 的 `.env`，已有项目文件需显式选择，不自动迁移其中的 Key：

```json
{
  "mcpServers": {
    "boring-moke": {
      "command": "npx",
      "args": ["--yes", "--package", "boring-moke-cli@0.2.0", "bmcli", "ig", "mcp", "--env-file", "D:\\projects\\BoringMokeCli\\.env"]
    }
  }
}
```

服务把选定 `.env` 的绝对路径传给子 CLI；默认或项目配置都遵循同样规则。相对 `--env-file` 基于宿主 cwd，客户端配置建议使用绝对路径。`--data-dir` 可覆盖任务目录，恢复保持一致。客户端 env 字段不填 Key。

## 五工具

| 工具 | 必填 | 可选 |
| --- | --- | --- |
| `generate_images` | `request_id,prompt` | `n,size,quality,format` |
| `edit_images` | `request_id,prompt,images` | `mask,n,size,quality` |
| `generate_images_batch` | `request_id,jobs` | `concurrency` |
| `generate_video` | `request_id,model,prompt` | `seconds,size,input_reference` |
| `generate_videos` | `request_id,jobs` | `concurrency` |

ID 为 ASCII 字母、数字、下划线或连字符，单任务最长 100 位、批次 90 位。批次最多 20 项、并发最大 3。图片模型来自选定配置，视频模型由调用方明确填写。

参考素材使用同机绝对路径或 HTTPS URL。提示词直接填 `prompt`，临时文件由服务处理。真实调用使用账户额度。`tools/list` 的实际 schema 是参数依据，尺寸和文件限制见 [USAGE.md](USAGE.md)。

## 结果、恢复与协议边界

`content[0].text` 是 CLI 结果 JSON。执行非零退出码时 `isError: true`，包括部分失败，成功条目仍保留。检查 `artifacts[].path` 与 `download_error`；路径属于服务电脑，不自动上传附件。

断线后复用原工具、原 ID 和原参数，或通过同机 CLI `resume ID` 恢复。项目配置需保持原 `--env-file`，默认用户配置则保持同一系统用户与数据目录。POST 结果未知先核对服务，不能自动换 ID 重提。

协议一行一条 UTF-8 JSON-RPC，输入最大 1 MiB。支持 `initialize`、`ping`、`tools/list`、`tools/call`，版本标识为 `2024-11-05`、`2025-03-26`、`2025-06-18`、`2025-11-25`，以初始化返回为准。

同连接顺序处理，长调用期间后续请求和通知排队；无 ID 通知忽略，没有即时协议取消保证。同步网络操作可能延迟本地中断，不承诺远端取消或退款。入口是本机 stdio，不是 HTTP/SSE。

本轮配置、CLI、MCP 和平台验证以完整源码的 `docs/TESTING.md` 及最终发布记录为准。模板服务与模型不因安装成功而视为真实联调通过。
