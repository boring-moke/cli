# BoringMokeCli 使用手册

## 1. 入口与安装

根命令 `bmcli` 与 `boring-moke-cli` 等价；功能 `image-generator` 的别名是 `ig`。原生程序运行不需要 Node.js；npm 启动器需要 Node.js 22+。

```powershell
.\bmcli.exe --help
.\bmcli.exe ig --help
.\bmcli.exe ig generate --help
```

注册表包尚未上传。发布成功后可使用 `npm i -g boring-moke-cli` 或 `cargo install boring-moke-cli --locked`。完整安装及平台范围见 [DISTRIBUTION.md](DISTRIBUTION.md)。

## 2. 单一 .env 与隐藏写入 Key

默认选择用户配置目录中的一个 `.env`，不会自动读取当前工作目录下的文件：

| 系统 | 默认文件 |
| --- | --- |
| Windows | `%APPDATA%\boring-moke-cli\image-generator\.env` |
| macOS | `$HOME/Library/Application Support/boring-moke-cli/image-generator/.env` |
| Linux | `${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli/image-generator/.env` |

首次使用推荐：

```sh
bmcli ig config set-key
bmcli ig config show --json
```

`config set-key` 要求在本机终端隐藏输入 Key，输入不回显。文件不存在时自动创建默认地址模板；文件已存在时只修改 `BMCLI_API_KEY`，保留其他配置。`--json` 的结果不会回传密钥。

自动化可用 `bmcli ig config set-key --stdin --json`，由宿主安全地向子进程 stdin 写入一行 Key（可带末尾换行）并关闭输入。不要把 Key 当作命令参数或聊天内容。交互隐藏输入需要终端，自动化使用 `--stdin`。

`config init` 仍用于创建空 Key 模板，不联网、不索取密钥，已存在时拒绝覆盖：

```dotenv
BMCLI_BASE_URL=https://api.ccimz.com
BMCLI_API_KEY=
BMCLI_IMAGE_MODEL=gpt-image-2-c
BMCLI_DATA_DIR=.bmcli-data
```

只有这四个配置键。`BMCLI_DATA_DIR` 的相对值以所选 `.env` 父目录为基准，媒体默认在其 `outputs/`。本次调用可用 `--data-dir` 另选数据位置，恢复时保持一致。

### 显式项目文件

全局 `--env-file PATH` 选定另一份文件，相对路径基于命令 cwd。已有项目文件不会自动迁移 Key，继续使用时明确指定：

```powershell
bmcli --env-file D:\projects\BoringMokeCli\.env ig config show --json
bmcli --env-file D:\projects\BoringMokeCli\.env ig config set-key
bmcli --env-file D:\projects\BoringMokeCli\.env ig generate --prompt "一只猫" --dry-run --json
```

默认文件尚未创建时，本地预览和配置查看允许非秘密默认值；需要密钥的操作仍失败。显式选定文件不存在时，普通查看或执行会报错；`config init` 和 `config set-key` 可以创建它。

`.env-sample` 可发布，真实配置仅本地保存，不进入 Git、Cargo 或 npm 包。`config show` 返回脱敏设置。不要在批次 JSON、MCP 配置或工具参数中填写 Key。

文件最大 64 KiB，支持 UTF-8 BOM、CRLF、空行、整行注释与单双引号值。未引号值可在空白后的 `#` 添加行尾注释。重复键、未知键和无效格式报错；不支持 export、多行值或变量展开，Key 不得有控制字符。

API 地址接受 HTTPS 根地址或 `/v1`，不得含账号、查询参数或片段。模板服务和模型的实际兼容性、权限与效果本轮未真实验证。

## 3. 命令和共用选项

| 命令 | 作用 |
| --- | --- |
| `bmcli ig generate` | 同一提示词生成 1–10 张图片 |
| `bmcli ig edit` | 编辑 1–16 张参考图，可带 PNG 蒙版 |
| `bmcli ig batch` | 最多 20 项图片生成任务 |
| `bmcli ig video` | 一个视频，自动查询和下载 |
| `bmcli ig video-batch` | 最多 20 项视频任务 |
| `bmcli ig config init` / `set-key` / `show` | 空模板 / 隐藏写 Key / 脱敏设置 |
| `bmcli ig doctor` | 本地检查；`--check-api` 额外只读模型查询 |
| `bmcli ig jobs list` / `show ID` | 查看本地请求及状态 |
| `bmcli ig resume ID` | 按保存的参数恢复 |
| `bmcli ig mcp` | MCP stdio 服务 |

| 选项 | 说明 |
| --- | --- |
| `--env-file PATH` | 全局配置文件路径；默认用户配置目录中的 `.env`，相对参数基于 cwd |
| `--json` | 单次 CLI 操作的结果 JSON 写 stdout，提示写 stderr |
| `--data-dir DIR` | 本次调用的数据目录；恢复时保持一致 |
| `--request-id ID` | 生成操作的稳定标识；省略时自动创建 |
| `--output-dir DIR` | 生成文件目录；`resume` 沿用原记录，不接受此项 |
| `--timeout SECONDS` | 默认 1800 秒，范围 0.01–86400；包含等待并发名额 |
| `--poll-interval SECONDS` | 视频查询间隔，默认 5 秒，范围 0.001–60 |
| `--dry-run` | 校验及预览，无需填写密钥、不联网、不保存请求 |

媒体选项仅适用于对应动作；未知、重复或不适用的参数报错。`--prompt` 与 `--prompt-file` 必须二选一，文件支持 UTF-8 BOM。提示词 1–32000 字符，提示词文件不超过 128 KB，批次 JSON 不超过 1 MiB。

单任务 ID 为 1–100 位 ASCII 字母、数字、下划线或连字符；批次最长 90 位。子任务使用 `批次ID-1` 等编号。

## 4. 图片生成和编辑

```powershell
bmcli ig generate --prompt "晨光中的咖啡馆" --n 2 --size 1536x1024 --quality medium --format png --request-id cafe-001 --json
bmcli ig generate --prompt-file .\examples\prompt.txt --size 1024x1024 --dry-run --json
bmcli ig edit --image .\assets\person.png --prompt "保留人物，把背景改成雪山" --size 1024x1024 --json
bmcli ig edit --image .\assets\scene.png --image .\assets\palette.jpg --mask .\assets\mask.png --prompt "按第二张参考图调整透明区域的配色" --json
```

`--n` 默认 1，范围 1–10。`--quality` 为 `auto|low|medium|high`，默认 `auto`；生成的 `--format` 为 `png|jpeg|webp`，默认 `png`。编辑不接受 `--format`。图片模型取自 `.env` 的 `BMCLI_IMAGE_MODEL`。

`--size` 默认 `auto`；自定义宽高须为 16 的倍数，最大边 3840，比例不超过 3:1，总像素 655360–8294400。模型实际支持和返回尺寸由服务决定。

参考图为 PNG、JPEG 或 WebP，单张小于 25 MiB；本地路径以当前工作目录为基准，也支持 HTTPS URL。蒙版为小于 4 MiB 的 PNG，透明部分是编辑区，尺寸须匹配首图；首图是 PNG 时本地可比对，其他格式由服务端验证。检查为文件头及基本元数据检查，不是完整解码器。

## 5. 视频和批次

```powershell
bmcli ig video --model MODEL --prompt "海浪缓缓拍打礁石" --seconds 8 --size 1280x720 --request-id coast-001 --json
bmcli ig video --model MODEL --reference .\assets\person.png --prompt "人物缓慢转头" --seconds 8 --json
bmcli ig batch --file .\examples\images.json --concurrency 2 --request-id pictures-001 --json
bmcli ig video-batch --file .\examples\videos.json --concurrency 2 --request-id movies-001 --json
```

视频 `--model` 必填，`MODEL` 须替换为服务账户支持的模型；`--seconds` 是正整数字符串，时长和尺寸组合由模型决定。统一视频接口不覆盖所有厂商扩展。

批次 JSON 可为数组或 `{"jobs":[...]}`。图片字段为 `prompt`、`n`、`size`、`quality`、`format`；视频字段为 `model`、`prompt`、`seconds`、`size`、`input_reference`。其中图片 `prompt` 必填，视频 `model` 与 `prompt` 必填；其余可选。

```json
{
  "jobs": [
    {"prompt": "晨雾中的山谷", "size": "1024x1024", "n": 1},
    {"prompt": "黄昏的海岸", "quality": "low"}
  ]
}
```

```json
[
  {"model": "MODEL", "prompt": "云层缓慢越过山顶", "seconds": "8"},
  {"model": "MODEL", "prompt": "镜头缓慢拉远", "input_reference": "./flower.png"}
]
```

批次素材相对路径以 JSON 文件所在目录为基准。最多 20 项，并发 1–3；结果顺序与输入一致。单项失败保留其他成功结果。图片批次是生成批次。

整批字段和参考素材在第一个生成 POST 前预检。预检有独立超时期限，之后各子任务从执行调用开始计算自己的期限，包含等待共享并发名额。HTTPS 素材的离线预检仅校验地址形式，真实执行才读取内容。

## 6. JSON 与退出码

单任务成功结果主要形状：

```json
{"request_id":"cafe-001","status":"completed","model":"gpt-image-2-c","artifacts":[{"index":1,"path":"D:\\results\\cafe-001\\1.png","sha256":"<sha256>"}]}
```

服务返回 URL 时可能附 `url`。下载失败有 `download_error`；没有有效 `path` 就不能声称已保存。批次返回 `status`、`succeeded`、`failed` 和带 `index` 的 `results`。失败结果包含 `error.code` 与 `error.message`。

`--dry-run` 返回 `status: "dry-run"`、`request_id`、`manifest` 和 `note`。`manifest` 包含版本、功能、任务类型、任务列表、素材哈希、服务地址、模型、输出位置、`created_at_unix`、并发和指纹。任务时间使用 Unix 秒；具体新增字段以实际输出为准。预检不保存清单。

| 退出码 | 含义 |
| --- | --- |
| `0` | 完整成功，或本地查询/预检成功 |
| `1` | 运行失败、未配置密钥或批次全部失败 |
| `2` | 参数或输入错误 |
| `3` | 部分任务或文件保存失败 |
| `130` | 用户中断 |

npm 启动器不能启动原生程序时，可能仅有 stderr 和退出码 1，没有 stdout JSON。`--help` 为可读帮助。MCP stdout 则是持续的 JSON-RPC，见 [MCP.md](MCP.md)。

## 7. 查看与恢复

```powershell
bmcli ig jobs list --json
bmcli ig jobs show coast-001 --json
bmcli ig resume coast-001 --json
bmcli --env-file D:\projects\BoringMokeCli\.env ig resume coast-001 --json
```

恢复保持原 `.env` 选定的服务、模型和数据目录。同 ID 改参数或本地素材内容会拒绝。已取得视频 ID 时继续查询；生成后保存失败仅重试原结果下载；POST 响应丢失时阻止自动重发，先核对服务控制台。

已完成文件缺失或内容改变时，可从原响应重新保存；临时 URL 过期可能无法恢复。尚未提交的任务需保留原素材；已保存响应的任务可在素材缺失时恢复查询或下载。

Ctrl+C 请求停止本地等待；同步 HTTP 可能要等响应或请求超时才返回。不能保证远端取消或退款，不能因断线盲目换 ID 重提。任务日志是恢复依据，核对前不要删除。

## 8. 诊断、目录和排错

`doctor` 检查本地设置，`doctor --check-api` 额外执行只读 `GET /v1/models`。模型列表成功不证明生成权限、额度或视频效果。本轮没有新服务密钥，不执行真实网络验证。

默认数据位置为 `.env` 所在目录的 `.bmcli-data/`，含 `requests/`、`jobs/`、`batches/`、`locks/` 和 `outputs/`。日志可能含提示词、文件路径、临时 URL 或 Base64 响应，按项目数据管理；`.env` 包含本机秘密，不能发布。

| 问题 | 处理 |
| --- | --- |
| 密钥未设置 | 在选定的本地 `.env` 填写 `BMCLI_API_KEY` |
| 找不到配置 | 通过 `config show --json` 查看用户配置路径；项目文件显式用 `--env-file` |
| config init 拒绝 | 文件已存在；用 `config set-key` 更新 Key，或显式选择新文件 |
| HTTP 401 / 模型拒绝 | 核对同一服务的密钥、模型权限与参数 |
| 限流 | 降低并发并检查其他进程 |
| ID 参数冲突 | 恢复原任务，或为新创作使用新 ID |
| 提交结果未知 | 先核对服务控制台，不自动重提 |
| 保存失败 | 修复目录权限或磁盘空间，按原 ID 恢复 |
| MCP 无输出 | 等待客户端握手；检查 stderr、程序路径和同用户配置；项目文件检查 `--env-file` |

命令结构见 [COMMANDS.md](COMMANDS.md)，实现边界见 [ARCHITECTURE.md](ARCHITECTURE.md)。本轮测试结果记录在完整本地交付的 `docs/TESTING.md`。
