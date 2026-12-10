# 更新记录

## 0.2.2 — 发布候选

- 恢复提示保留显式文件/分层配置语义，避免丢失二级覆盖。

- 默认auto与HTTP404修复进入本次发布准备；仅本地验证完成，本版CI与注册表验收尚未执行。

- 默认 `BMCLI_IMAGE_MODEL=auto`，每个新图片任务从服务模型列表选择最新 GPT Image 数字版本；配置模板与示例同步修正。
- 具体型号固定在任务记录中，同 ID 重跑和恢复保持原型号；显式型号与离线 dry-run 继续受支持。
- `doctor --check-api` 显示自动选择结果，以及配置的图片模型是否在服务列表中。
- HTTP 错误增加请求方法、路径及安全的服务端错误代码；保留失败诊断，同一任务继续阻止自动重复提交。

## 0.2.1 — 2026-12-11

- TTY首次运行与显式setup选择全局env/data根；非TTY/JSON/MCP/帮助/版本/dry-run不自动交互。
- 全局appHome/.env保存两根和公开Logto参数，一级功能与二级动作媒体覆盖；动作禁止DATA_DIR。
- 功能共享请求索引，按动作保存outputs；显式--env-file保持独立单文件。
- Native公共客户端DeviceFlow登录、脱敏状态、按resource刷新与退出；无AppSecret。
- 全局SQLite会话库与v2迁移、备份、检查、修复、恢复和显式清空。
- 源码MSRV升为Rust1.89；原生分发运行仍不需要Rust。
- 本地Rust165项通过（116模块、38CLI、11MCP），Clippy -D warnings与release构建通过；npm20通过、1项Windows上的POSIX检查跳过。
- 用户本人真实DeviceFlow登录成功，两个resource往返刷新均验签和audience通过，refresh token持久轮换；会话库schema2、integrity ok。
- 隔离profile的无参数TTY引导成功选择并保存两根，Key留空，无媒体请求。
- scope仅openid/profile/offline_access，未调用受保护MCP业务API，未执行真实logout撤销，保留用户登录。
- 真实PTY向导、异cwd发现、stdout重定向不交互门控通过。
- CI48643095574/head3280797四目标全成功：Windows165项，Unix各173项；原生构建、五tgz审计、Windows离线安装和CLI/MCP/auth/SQLite smoke通过。
- npm主包与四个平台包0.2.1已发布，latest为0.2.1；五包元数据、真实tarball/SRI/SHA-256核对通过。
- 全新prefix/cache官方注册表安装与CLI/MCP/配置/SQLite smoke通过；用户全局npm双入口0.2.1验证通过，既有认证会话保留。


## 0.2.0 — 2026-12-11

npm 主包与四个平台包 0.2.0 已于 2026-12-11 发布；crates.io、GitHub Releases、winget、Homebrew 尚未上架。

- Rust 原生核心，提供 `bmcli` 与 `boring-moke-cli`。
- 根命令、一级 `image-generator/ig` 与五项媒体动作。
- CLI JSON / 退出码和 MCP stdio 五工具双接入。
- 统一使用本地 `.env` 与全局 `--env-file`；发布空 Key 的 `.env-sample`。
- 模板默认服务为 `https://api.ccimz.com`，数据相对配置文件父目录。
- `config init` 跨平台创建模板并拒绝覆盖，配置查看脱敏。
- 默认配置保存在各平台的用户配置目录，任意工作目录共用一级功能的 Key。
- `ig config set-key` 提供隐藏输入和 `--stdin`，原子更新本地 `.env`，不回传 Key。
- 稳定请求 ID、素材哈希、并发、持久化与防重复计费恢复。
- npm 薄启动器和平台包、Cargo 源码包、MIT OR Apache-2.0 双许可。
- 发布产物排除实际配置、Key、任务记录与媒体日志。
- 模板服务与模型本轮未真实联调，不新增网络或收费媒体调用。

- 四平台原生构建及五个 npm tgz 审计通过；ARM 工作流容量重试未改变功能源码。
- Windows CI 产物离线安装与真实注册表在线安装的 CLI / 配置 / MCP smoke 均通过；五包公开 SRI 与 CI 产物一致。
