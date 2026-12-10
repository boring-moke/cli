# 本轮测试报告

日期：2026-12-10（Asia/Shanghai）。本报告针对当前本地 `.env` 配置实现，最终测试数量和构建信息由本轮执行结果填写。

## 实际结果

| 项目 | 结果 |
| --- | --- |
| Rust 单元与集成测试 | 80/80 通过：42 项模块测试、28 项 CLI 集成、10 项 MCP 集成 |
| fmt / clippy / release 构建 | Windows x64 通过；Clippy 开启 `-D warnings` |
| npm 启动器与平台包测试 | 19 通过、0 失败；1 项 POSIX 权限检查在 Windows 跳过 |
| CLI / MCP 的绝对 `--env-file` 传递 | 通过：异 cwd 子进程正确读取选定文件，四个同名进程变量不能覆盖 |
| 配置模板跨平台创建与拒绝覆盖 | Windows 通过：只创建空 Key 的 `.env`，已有文件保持不变；其他 OS 待 CI |
| Cargo / npm 排除实际 `.env` | 通过：Cargo 28 文件仅有 `.env-sample`；实际 npm 主包与平台包均排除根和子目录 `.env`、测试密钥 |
| 解包源码编译和本地安装 | Cargo 解包编译通过；npm 离线、禁用安装脚本安装成功；CLI 配置检查和 MCP 五工具发现成功 |
| npm / crates.io 真实发布 | 未执行 |
| 新服务真实只读或媒体调用 | 未执行，无服务 Key |

模板默认地址为 `https://api.ccimz.com`，模型为 `gpt-image-2-c`。本轮没有真实联网检查，也没有收费生成。服务协议、模型权限、视频参数和媒体效果尚未验证。离线模拟不能当作该服务的真实成功证据。

本次实际工具链为 Windows x64、Rust/Cargo 1.94.1、Node.js 24.19.0、npm 11.17.0。Windows 发布 EXE 的 ASCII 品牌扫描、源码与文档大小写不敏感扫描均无禁留信息；初始化模板与配置显示只输出空密钥状态。测试未读取其他应用的凭证文件。

## 核心验收

- 默认 cwd 的 `.env`，显式 `--env-file`，数据相对文件父目录。
- 四键解析、空 Key、脱敏、错误格式、重复或未知键；模板独占新建不覆盖。
- 默认文件缺失的本地预览与显式缺失文件报错。
- CLI 参数、BOM、提示词和批次路径；非法输入在收费 POST 前失败。
- 稳定 ID、素材哈希、锁、未知 POST 防重提、查询与下载恢复。
- 并发、顺序、部分失败、stdout JSON、stderr 和退出码。
- MCP 握手、发现、五工具、text 结果、`isError` 和配置路径传递。
- npm 平台选择、版本与二进制检查、打包白名单、无安装脚本。
- 所有发布产物无实际 `.env`、密钥、任务记录和媒体日志。

## 复现

```powershell
cargo test --locked
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
node --test npm/tests/*.test.cjs
cargo package --list --locked
cargo publish --dry-run --locked
```

无网络预览：

```powershell
.\bmcli.exe ig config init
.\bmcli.exe ig config show --json
.\bmcli.exe ig generate --prompt "海边的猫" --dry-run --json
.\bmcli.exe ig batch --file .\examples\images.json --dry-run --json
```

已有 `.env` 时初始化会拒绝覆盖，应查看或编辑现有文件。测试使用模拟媒体字节和虚假 Key，不能证明真实视频可播放或服务模型可用。同步 HTTP 的中断可能等请求返回或超时。MCP 长工具调用期间后续协议消息排队。
