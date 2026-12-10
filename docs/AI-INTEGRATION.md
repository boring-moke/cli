# AI 调用：CLI 与 MCP

终端型 agent 执行 CLI 读取结果 JSON / 退出码；MCP 客户端启动 `bmcli ig mcp`。两种接口复用同一配置选择、任务记录和恢复规则。

## 默认用户配置与安全写 Key

默认文件是用户配置目录中的 `boring-moke-cli/image-generator/.env`，不会自动读取 cwd 下的文件。Windows 使用 `%APPDATA%`；macOS 使用 `$HOME/Library/Application Support`；Linux 使用 `${XDG_CONFIG_HOME:-$HOME/.config}`。

用户在本机终端隐藏输入：

```sh
bmcli ig config set-key
bmcli ig config show --json
```

自动化调用 `bmcli ig config set-key --stdin --json`，宿主通过子进程 stdin 安全写入单行 Key 并关闭输入。Key 不进入 argv，也不在 JSON 结果中回传。没有文件时创建默认模板；已有文件只修改 Key。不要在对话中请求或保存真实密钥。

选用已有项目文件时，显式传 `--env-file`；相对路径基于调用 cwd。不会自动迁移项目密钥，后续恢复保持同一文件和数据目录。

## MCP 配置

默认用户配置不受宿主工作目录影响：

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

使用项目配置时，在 args 追加 `["--env-file","D:\\projects\\BoringMokeCli\\.env"]`。服务将选定的绝对路径传给子 CLI。不在 MCP 配置的 env 字段填 Key。更多配置见 [MCP.md](MCP.md)。

## CLI 结果和退出码

以参数数组执行，避免拼接可执行 shell 字符串；长提示词通过 UTF-8 文件与 `--prompt-file`。默认配置可直接调用：

```sh
bmcli ig generate --prompt-file ./prompt.txt --request-id agent-cat-001 --dry-run --json
```

`--json` 为一个 stdout 结果对象，stderr 为提示。`--help` 是可读帮助。npm 启动器失败可能仅有 stderr 和退出码 1。

| 退出码 | 处理 |
| --- | --- |
| 0 | 核对并交付 `artifacts[].path` |
| 1 | 检查配置、账户、服务或全部任务失败 |
| 2 | 修正参数或输入 |
| 3 | 保留成功条目，按原 ID 恢复 |
| 130 | 本地中断，保留 ID 与数据目录 |

## MCP 工具与恢复

五工具为 `generate_images`、`edit_images`、`generate_images_batch`、`generate_video`、`generate_videos`，全部必填稳定 `request_id`。提示词直接使用 `prompt`，临时文件由服务管理。

`content[0].text` 为结果 JSON。非零执行结果包括部分失败均标记 `isError`，成功条目仍保留。本地路径属于服务所在电脑，不自动上传附件。

为新创作生成新 ID；断线、超时和下载失败复用原 ID 与参数。默认配置下可 `bmcli ig resume ID`；项目配置恢复继续显式传入原 `--env-file`。POST 结果未知时先核对服务，不能自动换 ID 重提。

服务顺序处理协议消息，长调用使后续 ping 和通知排队，没有即时取消保证。同步 HTTP 可能延迟本地中断处理；停止等待不保证远端取消或退款。

`--dry-run` 无需 Key、不联网；`doctor --check-api` 是只读网络操作。模板服务与模型本轮尚未真实验证。安装及 CI 结果以最终发布记录为准。
