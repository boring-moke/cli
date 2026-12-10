# AI 调用：CLI 与 MCP

终端型 agent 执行 CLI 并读取结果 JSON / 退出码；MCP 客户端启动 `bmcli ig mcp` 并调用五工具。两种接口复用任务记录与恢复规则。

## 配置位置

唯一配置文件是本地 `.env`。AI 宿主可能使用不同工作目录，应明确传入绝对 `--env-file`。由用户在本机编辑 API Key，客户端示例不包含密钥。

```powershell
bmcli --env-file D:\projects\BoringMokeCli\.env ig generate --prompt-file .\prompt.txt --request-id agent-cat-001 --dry-run --json
```

MCP 配置：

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

服务把选定文件的绝对路径传给子 CLI。完整配置及五工具字段见 [MCP.md](MCP.md)。

## CLI 参数与结果

使用参数数组调用，避免把用户提示词拼进可执行 shell 字符串；长提示词用 UTF-8 文件和 `--prompt-file`。`--json` 的 stdout 为单个结果对象，stderr 为提示；`--help` 是可读帮助。

npm 启动器无法启动二进制时，可能仅有 stderr 和退出码 1。先检查退出码和输出是否存在，再解析 JSON。发布后的 npm/npx 需要 Node.js 22+，原生程序不需要。

| 退出码 | 处理 |
| --- | --- |
| 0 | 检查并交付本地 `artifacts[].path` |
| 1 | 核对配置、账户、远端或全部任务失败 |
| 2 | 修正参数 / 输入 |
| 3 | 保留成功条目，按原 ID 恢复 |
| 130 | 本地等待中断，保留 ID 和数据目录 |

## MCP 结果

五工具为 `generate_images`、`edit_images`、`generate_images_batch`、`generate_video`、`generate_videos`；全部必填 `request_id`。提示词直接使用 `prompt`，临时文件由服务管理。

工具 `content[0].text` 是结果 JSON。非零执行结果包括部分失败均标记 `isError: true`，成功条目仍保留。`artifacts[].path` 是服务所在电脑的本地路径，不会自动上传为附件。

服务串行处理协议请求，长生成会使 ping 与通知排队；当前没有即时协议取消保证。客户端工具超时应覆盖媒体等待时间。

## ID 与恢复

每个新创作生成并保存一个稳定 ID；同操作的重试、断线、超时、下载失败继续使用原 ID 和参数。保持同一 `.env` 和数据目录。

```powershell
# 已有用户创作授权后执行；使用账户额度
bmcli --env-file D:\projects\BoringMokeCli\.env ig generate --prompt-file .\prompt.txt --request-id agent-cat-001 --json
bmcli --env-file D:\projects\BoringMokeCli\.env ig resume agent-cat-001 --json
```

MCP 可用原工具、原 ID 和相同参数恢复；同机 CLI 的 `resume` 也可读取保存清单。POST 结果未知时先核对服务控制台，不自动换 ID 重提。Ctrl+C 不保证远端取消或退款。

`--dry-run` 无需填写密钥、不联网；`doctor --check-api` 是只读网络检查。模板地址与模型本轮尚未真实验证。任务清单可能含提示词、路径和临时 URL，应按项目数据保护。
