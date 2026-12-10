# 0.2.2 AI 调用：CLI 与 MCP

## 机器模式与引导

非 TTY、`--json`、MCP、`--help`、`--version`、`--dry-run` 不自动进入向导。缺配置返回 actionable 信息与 `nextCommand`，宿主可展示给用户。不要把模型自动执行的无动作调用变成阻塞等待输入。

人工终端可 `bmcli setup`；TTY 根命令或 ig 无动作且缺配置/数据也会引导。自动化可明确初始化两根：

```sh
bmcli config init --env-root /absolute/env --data-root /absolute/data --json
bmcli config show --json
```

全局 appHome/.env 记录根目录与公开登录参数。功能/动作文件按层级覆盖，动作不能覆盖数据目录。显式 `--env-file` 是独立单文件模式，不合并层级。见 [CONFIGURATION.md](CONFIGURATION.md)。

## 凭证与会话

媒体 Key 用 `ig config set-key` 隐藏输入，自动化可通过 `--stdin` 安全写一行后关闭输入。Key 不进 argv、JSON 或模型对话。全局文件不含 App Secret 或真实 token。

云登录是显式 `auth login` 的用户授权，MCP 不自动触发。会话在全局 SQLite，`auth status --json` 只读脱敏状态。资源 token 按 audience 分开取得/验证；不把另一个资源 token 复用。数据库清空和修复不作为普通请求失败的自动恢复动作。

## CLI 合同

用参数数组调用，长文本通过 `--prompt-file`。`--json` 写一个 stdout 结果，stderr 为提示；启动器失败可能仅有 stderr，无 JSON。

| 退出码 | 处理 |
| --- | --- |
| 0 | 检查本地 artifacts 路径并交付 |
| 1 | 核对配置、登录、账户或全部任务失败 |
| 2 | 修正参数/输入 |
| 3 | 保留成功项，按原 ID 恢复 |
| 130 | 本地中断，保留 ID 与数据位置 |

缺配置时优先解析 `nextCommand` 并让用户选择下一步。帮助是可读输出。新功能机器结果字段以实际0.2.2输出为准，不继承旧版测试结论。

## MCP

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

默认按工具动作加载功能与动作覆盖，不要人为追加 --env-file 压平成单文件。用户选择独立文件时才明确传入该选项。五媒体工具与稳定 ID 要求不变，详见 [MCP.md](MCP.md)。

## 自动型号与恢复

新图片操作的auto只在首次提交前选择一次服务实际型号；同一请求ID保持具体型号，恢复不跟随最新版本。dry-run离线不解析auto。遇404先读安全诊断并核对doctor模型列表，不自动换ID重提。已有显式自定义型号不自动替换。恢复提示保留原来的显式文件或分层模式，不强制添加--env-file压平动作覆盖。

## 持久化与恢复

功能目录共享 requests/jobs/batches/locks，动作输出分别位于 data/feature/operation/outputs。别名规范化后共用同一请求索引。每个新创作用新 ID，断线或保存失败保持原 ID、参数、配置和数据位置。

MCP text 为结果 JSON，非零/部分失败标记 isError，成功项保留。文件属于服务电脑，不自动上传附件。POST 结果未知先核对服务，不能自动换 ID 重提。

本地取消可能等待同步网络返回，长 MCP 调用使后续消息排队，不保证远端取消或退款。真实媒体操作仍使用服务额度。
