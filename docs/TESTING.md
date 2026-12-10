# 发布预检测试记录

记录日期：2026-12-11（Asia/Shanghai）。本轮覆盖默认用户配置目录与隐藏写入 Key；四平台新 CI 和真实 npm 发布仍待完成。

## 本地实际结果

| 项目 | 结果 |
| --- | --- |
| Windows Rust 模块测试 | 52/52 通过 |
| Windows CLI 集成测试 | 33/33 通过 |
| Windows MCP 集成测试 | 10/10 通过 |
| Rust 合计 | **95/95 通过** |
| Clippy | `-D warnings` 通过 |
| 隐藏输入真实 PTY 检查 | 通过：输入不回显，结果不回传 Key |
| 默认用户目录与显式项目文件 | 已覆盖；不自动读取 cwd 的 `.env` |
| `config set-key --stdin` | 已覆盖单行输入，不把 Key 当命令参数 |
| 配置保留与更新 | 已覆盖：只修改 Key、保留其他设置、原子更新 |
| npm 启动器与平台包测试 | 19 通过、0 失败；Windows 跳过 1 项 POSIX 权限检查 |
| Cargo 包清单 | 28 个文件，仅含 `.env-sample`，无实际 `.env` |
| npm 最终包清单及安装 smoke | 待最终检查 |
| npm 真实发布 | 认证已就绪，待新 CI 和本次实际上传 |
| crates.io 发布 | 尚未发布 |
| 服务真实只读或收费媒体调用 | 本轮未执行 |

以上是本地 Windows 记录，不能据此声明所有平台已通过。fmt、release 产物、最终打包与安装结果以本轮最终检查补充。

## 四平台新 CI

本次用户配置目录及 `set-key` 修改后的新工作流尚待触发和验证：

| 目标 | 本轮 CI 状态 |
| --- | --- |
| Windows x64 / `x86_64-pc-windows-msvc` | 待新 CI |
| Linux x64 GNU / `x86_64-unknown-linux-gnu` | 待新 CI |
| macOS arm64 / `aarch64-apple-darwin` | 待新 CI |
| macOS x64 / `x86_64-apple-darwin` | 待新 CI |

不得用此前提交的工作流结果替代此次提交。实际发布记录应附最终 commit、CI run 和各目标结果。

## 配置与安全验收

默认只选择用户配置目录中的一个 `.env`：

- Windows：`%APPDATA%\boring-moke-cli\image-generator\.env`。
- macOS：`$HOME/Library/Application Support/boring-moke-cli/image-generator/.env`。
- Linux：`${XDG_CONFIG_HOME:-$HOME/.config}/boring-moke-cli/image-generator/.env`。

显式 `--env-file` 相对调用 cwd，数据相对选定文件父目录。已有项目文件需显式指定，不自动迁移真实 Key。

`config set-key` 隐藏输入；`--stdin` 供宿主通过 stdin 写入单行并关闭输入。文件缺失时创建默认模板，存在时仅更新 Key。JSON 不回传密钥。`config init` 仍创建空 Key 且拒绝覆盖。

其他验收包含参数/BOM/路径、非法输入提交前失败、稳定 ID、素材哈希、文件锁、未知 POST 防重提、查询与下载恢复、并发与部分失败、CLI JSON/退出码、MCP 五工具和配置路径传递。

实际 `.env`、Key、任务记录和媒体不进入发布包；最终包清单仍需按本次变更复核。

## 服务验证范围

模板默认地址为 `https://api.ccimz.com`，模型为 `gpt-image-2-c`。本轮没有真实服务调用，也没有收费生成。协议兼容性、模型权限、视频参数和媒体效果尚未验证。模拟媒体字节和本地测试不能作为真实服务成功的证据。

同步 HTTP 的中断可能等请求返回或超时，MCP 长调用期间后续协议消息排队。测试不构成远端即时取消或退款保证。

## 复现本地预检

```powershell
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
cargo fmt --all --check
cargo build --release --locked
node --test npm/tests/*.test.cjs
cargo package --list --locked
cargo publish --dry-run --locked
```

无网络预览可使用 `bmcli ig config show --json` 与 `bmcli ig generate --prompt "海边的猫" --dry-run --json`。测试写 Key 应使用专用临时 `--env-file` 和虚假测试值，不触碰用户真实配置。
