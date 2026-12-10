# 0.2.1 命令规划

**0.2.1本地与四平台CI通过；npm五包发布、注册表核对和真实在线安装验收均已通过。** 参数以该版 `--help` 为准，证据见测试与发布记录。两个根命令 `bmcli` / `boring-moke-cli` 等价，功能 `image-generator` / `ig` 规范化为同一目录。

```text
bmcli
├── setup
├── config show
├── config init --env-root PATH --data-root PATH
├── auth login | status | refresh | logout
├── db status | check | migrate | backup | repair | restore | clear
└── image-generator | ig
    ├── generate | edit | batch | video | video-batch
    ├── mcp
    ├── config setup | init | set-key | show
    ├── doctor [--check-api]
    ├── jobs list | show ID
    └── resume ID
```

全局选项：`--json`、`--env-file PATH`、媒体 `--data-dir DIR`。无动作的根 / ig 在 TTY 且配置或数据缺失时可启动引导；非 TTY、JSON、帮助、版本、MCP、dry-run 不自动交互。

## 全局与功能配置

| 命令 | 含义 |
| --- | --- |
| `setup` / `ig config setup` | 同一首次运行向导，选择全局 env/data 根，已有配置不覆盖 |
| `config init --env-root PATH --data-root PATH` | 明确创建全局目录与公开登录参数 |
| `config show` | 查看全局布局与公开参数 |
| `ig config init` | 创建功能媒体模板，拒绝覆盖 |
| `ig config set-key [--stdin]` | 隐藏输入或安全单行 stdin，只更新 Key |
| `ig config show` | 查看有效媒体设置与来源 |

全局 appHome/.env 只有两根及三个公开 Logto 字段。功能级可覆盖四项媒体设置，动作级只允许 Key / 地址 / 模型。显式 `--env-file` 为独立单文件，不合并层级。

## 媒体动作

| 动作 | 主要输入 |
| --- | --- |
| `ig generate` | `--prompt` 或 `--prompt-file`，`--n --size --quality --format` |
| `ig edit` | 提示词，重复 `--image`，可选 `--mask --n --size --quality` |
| `ig batch` | `--file`、`--concurrency 1..3` |
| `ig video` | 提示词，必填 `--model`，可选 `--seconds --size --reference` |
| `ig video-batch` | `--file`、`--concurrency 1..3` |
| `ig resume ID` | 原参数恢复，`--timeout --poll-interval --dry-run` |
| `ig mcp` | stdio JSON-RPC，五媒体工具 |

生成动作共用 `--request-id --output-dir --timeout --poll-interval --dry-run`。详细范围见 [USAGE.md](USAGE.md)，MCP schema 见 [MCP.md](MCP.md)。

## 云登录与数据库

`auth login`：`--endpoint URL --client-id ID --resource URL(可重复) --scope NAME(可重复) --timeout SECONDS --no-browser`。

`auth status` 只读本地脱敏信息；`auth refresh [--resource URL]` 切换单个资源；`auth logout [--local-only]` 控制本地退出，默认尝试远端撤销。详见 [AUTH.md](AUTH.md)。

`db status/check/migrate/repair`；`db backup [--output PATH]`；`db restore --from PATH`；`db clear --force`。使用全局 dataRoot，不受功能媒体 `--data-dir` 影响。详见 [DATABASE.md](DATABASE.md)。

新增一级功能时，在 Rust 编译期枚举与路由注册名称、别名、帮助、配置层级和结果合同，不通过动态插件加载。命名和别名始终归一化，避免分裂请求目录。
