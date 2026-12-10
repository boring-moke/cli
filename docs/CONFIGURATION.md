# 0.2.2 配置与目录

## 应用目录与全局文件

`appHome` 为用户配置目录中的 `boring-moke-cli`：

| 系统 | appHome |
| --- | --- |
| Windows | `%APPDATA%\boring-moke-cli` |
| macOS | `$HOME/Library/Application Support/boring-moke-cli` |
| Linux | `${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli` |

全局配置为 `appHome/.env`，记录 env/data 两个根目录和公开的登录参数：

```dotenv
BMCLI_ENV_ROOT=env
BMCLI_DATA_ROOT=data
BMCLI_LOGTO_ENDPOINT=https://oss.mokeaigc.ai
BMCLI_LOGTO_CLIENT_ID=999laljqgfahhh7wi1sns
BMCLI_LOGTO_RESOURCE="https://www.mokeaigc.ai/mcp https://www.mokeaigc.com/mcp"
```

根目录的相对值以全局文件所在目录为基准，默认即 `appHome/env` 与 `appHome/data`。客户端 ID 和 resource 是公开参数；Native 公共客户端不配置 App Secret。真实会话令牌不写入全局 `.env`。

## 功能和动作覆盖

媒体设置按以下顺序合并，越具体的文件覆盖同名媒体字段：

```text
envRoot/
  image-generator/
    .env
    generate/.env
    edit/.env
    batch/.env
    video/.env
    video-batch/.env
```

功能与动作文件可选，媒体字段为：

```dotenv
BMCLI_API_KEY=
BMCLI_BASE_URL=https://api.ccimz.com
BMCLI_IMAGE_MODEL=auto
```

`auto` 为默认策略。每个新图片、编辑或图片批次在提交前只读查询 `/v1/models`，从 `gpt-image-数字版本` 系列选择最新版本；按数值比较版本（如 2.10 大于 2.9），同版本依次比较服务的 `created` 时间、优先无变体的名称，再按名称确定排序。只使用服务实际返回的名称，没有候选时停止，不回退到写死的型号。

本次选定的具体名称保存在请求记录中；同 ID 重跑或恢复沿用该名称，不因服务更新而切换。`--dry-run` 不联网，保留 `auto` 待真实提交时解析。视频继续使用命令中显式指定的 `--model`。

设置具体名称（如 `BMCLI_IMAGE_MODEL=gpt-image-2`）可固定型号，不执行自动查询。`bmcli ig doctor --check-api --json` 返回配置策略、`api.resolved_image_model` 与 `api.image_model_listed`。已有 `.env` 的显式模型值不会随默认值更新自动替换。若旧默认明确为 `gpt-image-2-c`，且希望跟随服务最新版本，手动将该行改为 `BMCLI_IMAGE_MODEL=auto`；其它自定义型号保持原样。检查功能文件、动作覆盖文件或显式单文件中实际生效的值，只修改目标模型行，保留Key和数据位置。修改仅影响新请求；旧请求的固定型号不变。

一级功能文件还可设置 `BMCLI_DATA_DIR`；为空时继承全局 `dataRoot/image-generator`，相对路径以该功能文件父目录为基准。二级动作文件只接受上述三个媒体字段，禁止 `BMCLI_DATA_DIR`，避免动作之间分裂请求索引。没有对应文件或字段时沿用上级值或非秘密默认值；真实媒体操作仍需有效 Key。

`ig` 规范化为 `image-generator`，动作使用 `generate`、`edit`、`batch`、`video`、`video-batch`。别名不会创建第二套目录。

## 数据目录

```text
dataRoot/
  bmcli.sqlite3
  image-generator/
    requests/
    jobs/
    batches/
    locks/
    generate/outputs/
    edit/outputs/
    batch/outputs/
    video/outputs/
    video-batch/outputs/
```

功能级请求索引共享，动作媒体分目录保存；同一个请求 ID 的恢复仍访问同一功能数据空间。一级 `BMCLI_DATA_DIR` 或命令 `--data-dir` 只影响媒体数据，云登录数据库始终使用全局 `dataRoot/bmcli.sqlite3`。SQLite 存储全局会话与应用状态，不替代媒体文件及持久请求日志。

## 显式单文件模式

`--env-file PATH` 保持独立单文件语义，不合并上述功能或动作覆盖。相对路径基于调用 cwd。该文件可继续包含 `BMCLI_API_KEY`、`BMCLI_BASE_URL`、`BMCLI_IMAGE_MODEL` 和 `BMCLI_DATA_DIR`；相对数据位置以该文件父目录为基准。

```powershell
bmcli --env-file D:\projects\BoringMokeCli\.env ig config show --json
bmcli --env-file D:\projects\BoringMokeCli\.env ig generate --prompt "一只猫" --dry-run --json
```

已有 0.2.0 或项目单文件不会被自动迁移真实 Key。希望继续使用时明确传入路径；选择新层级布局时，保留并核对原文件与任务日志。

## 初次引导

TTY 终端运行根命令或 `ig` 且没有动作时，配置或数据缺失会进入引导，选择 env/data 两个根。也可显式 `bmcli setup` 或 `bmcli ig config setup`。已有配置不覆盖，自定义根通过全局 `appHome/.env` 保存，没有额外路径指针文件。

非 TTY、JSON、MCP、帮助、版本查询和 dry-run 不自动进入向导。需要配置时返回可操作提示与 `nextCommand`，供宿主或用户选择下一步。

自动化可明确创建全局目录设置：

```powershell
bmcli config init --env-root D:\bmcli\env --data-root D:\bmcli\data
bmcli config show --json
bmcli ig config show --json
```

根 `config show` 展示全局布局及公开登录参数；`ig config show` 展示有效媒体设置与来源。`ig config set-key` 仍支持隐藏输入和单行 `--stdin`。实际 Key 不放入全局文件。

各版本配置、引导、模型选择与发布证据见完整源码中的 `docs/TESTING.md`。
