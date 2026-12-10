# 更新记录

## 0.2.0 — 2026-12-11

首次 npm 分发版本；crates.io 尚未发布。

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
