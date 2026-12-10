# MCP stdio 接入

`bmcli ig mcp` 提供五项媒体工具。stdin/stdout 为逐行 JSON-RPC，进度写 stderr。启动后等待客户端消息，不打印欢迎文本属于正常行为。

## 客户端配置

推荐使用原生程序和本地 `.env` 的绝对路径：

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

在本机先执行 `bmcli ig config init` 创建模板，并由用户编辑该 `.env`。不在客户端配置的 `env` 字段或工具参数里填写 Key。服务将选定的绝对文件路径传给子 CLI。宿主 cwd 不同会影响默认 `.env`，因此桌面客户端或 npx 应显式选定文件。

npm 发布成功、全局安装且 PATH 正确后：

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

固定 npm 版本的配置也仅在发布成功后使用：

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

npm 启动器需要 Node.js 22+。Windows 部分客户端需 `npx.cmd` 或 `cmd /c`；原生 EXE 绝对路径可以避免 shim 差异。不同客户端的配置文件位置与外层格式以各自文档为准。可加全局 `--data-dir`，恢复时保持同一目录。

## 五工具与参数

| 工具 | 必填 | 可选 |
| --- | --- | --- |
| `generate_images` | `request_id,prompt` | `n,size,quality,format` |
| `edit_images` | `request_id,prompt,images` | `mask,n,size,quality` |
| `generate_images_batch` | `request_id,jobs` | `concurrency` |
| `generate_video` | `request_id,model,prompt` | `seconds,size,input_reference` |
| `generate_videos` | `request_id,jobs` | `concurrency` |

所有 ID 都必填。单任务最长 100 位，批次最长 90 位，使用 ASCII 字母、数字、下划线或连字符。批次最多 20 项，并发最大 3。图片模型取自选定 `.env`；视频模型由调用方明确填写。

参考素材使用同机绝对路径或 HTTPS URL。提示词直接填 `prompt`，临时文件由服务处理，工具没有要求用户填写的 `prompt_file`。

```json
{"request_id":"mcp-cat-001","prompt":"海边的橘猫，柔和晨光","n":1,"size":"1024x1024","quality":"low","format":"png"}
```

真实调用会使用账户额度。`tools/list` 的 schema 是参数校验依据，更多文件及尺寸限制见 [USAGE.md](USAGE.md)。

## 结果与恢复

`content[0].text` 是直接可解析的 CLI 结果 JSON，没有额外的 `exit_code/result` 包装。执行非零退出码时 `isError: true`，包括部分失败或保存失败的退出码 3，成功条目仍保留。

检查每项 `artifacts[].path` 与 `download_error`。路径属于服务所在电脑，工具不会自动上传附件。断线不代表任务没有提交，复用原工具、原 ID、原参数恢复；或在同机用同一 `--env-file` 执行 `bmcli ig resume ID`。POST 结果未知时先核对服务控制台。

## 协议与边界

一行一条 UTF-8 JSON-RPC，输入最大 1 MiB，JSON 内换行需转义。stdout 只写协议，stderr 写日志。支持 `initialize`、`ping`、`tools/list`、`tools/call`。

支持版本标识 `2024-11-05`、`2025-03-26`、`2025-06-18`、`2025-11-25`；初始化返回实际选择的版本。`serverInfo.name` 为 `boring-moke-cli`。无 ID 通知忽略，不产生响应。

同一连接顺序处理。长任务期间后续请求或取消通知排队，没有 `notifications/cancelled` 即时取消。批次内部仍可并发。同步 HTTP 可能延迟处理本地中断，不能保证远端取消或退款。入口是本机 stdio，不是 HTTP/SSE 服务。

本轮结果记录在完整本地交付的 `docs/TESTING.md`。模板服务 `https://api.ccimz.com` 及其默认模型尚未真实联调；本轮不新增网络或收费媒体调用。
