# 命令规划

统一结构为 `根命令 → 一级功能 → 二级动作 → 参数`。`boring-moke-cli` 与 `bmcli` 等价；`image-generator` 与 `ig` 等价。

```text
boring-moke-cli | bmcli
├── --help / --version
├── --env-file PATH
├── --data-dir DIR / --json
└── image-generator | ig
    ├── generate
    ├── edit
    ├── batch
    ├── video
    ├── video-batch
    ├── mcp
    ├── config init | set-key | show
    ├── doctor [--check-api]
    ├── jobs list | show ID
    └── resume ID
```

| 动作 | 主要参数 |
| --- | --- |
| `generate` | `--prompt` 或 `--prompt-file`；`--n --size --quality --format` |
| `edit` | 提示词；重复 `--image`，可选 `--mask --n --size --quality` |
| `batch` | `--file`，`--concurrency 1..3` |
| `video` | 提示词；`--model` 必填；`--seconds --size --reference` |
| `video-batch` | `--file`，`--concurrency 1..3` |
| `mcp` | stdin/stdout JSON-RPC；全局 `--env-file`、`--data-dir` |
| `config init` | 在选定位置创建空 Key 的 `.env` 模板，拒绝覆盖 |
| `config set-key` | 隐藏输入 Key；`--stdin` 读取单行输入，已有文件只更新 Key |
| `config show` | 显示选定 `.env` 的脱敏设置 |
| `doctor` | 可选 `--check-api` |
| `jobs list` / `jobs show ID` | 本地任务查询 |
| `resume ID` | `--timeout --poll-interval --dry-run` |

生成共用 `--request-id --output-dir --timeout --poll-interval --dry-run`。`--env-file`、`--data-dir`、`--json` 为全局选项；`mcp` 的 stdout 始终专用于协议。

```powershell
bmcli --env-file D:\projects\BoringMokeCli\.env ig generate --prompt "一只猫" --dry-run --json
boring-moke-cli image-generator generate --prompt "一只猫" --dry-run --json
bmcli --help
bmcli ig --help
bmcli ig generate --help
bmcli ig mcp --help
```

默认配置是用户配置目录中的单个 `.env`；不自动读取 cwd 下的文件。`--env-file` 显式选择项目文件，相对路径基于 cwd。`config set-key --stdin` 由宿主通过 stdin 传入一行 Key 并关闭输入，Key 不作为参数且不在 JSON 中返回。别名不会改变配置位置、数据目录或任务身份。帮助按根、功能、动作逐层展开，未知命令或不适用参数报错。

## 维护者扩展

在 `src/cli.rs` 的 `Feature` 一级功能枚举增加功能及动作，再实现对应路由；两个二进制共用 `src/lib.rs` 执行入口。新功能需定义参数、帮助、结果 JSON、退出码、测试和数据命名空间。当前采用编译期路由，没有动态加载命令。

媒体动作与 MCP 五工具的映射见 [MCP.md](MCP.md)，输入格式和配置规则见 [USAGE.md](USAGE.md)。
