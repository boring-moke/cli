# 许可证与第三方范围

BoringMokeCli 原创源码采用 **MIT OR Apache-2.0** 双许可证，使用者可选择其中一种，条文见 [LICENSE-MIT](LICENSE-MIT) 与 [LICENSE-APACHE](LICENSE-APACHE)。Rust 和 npm 依赖保留各自许可证与通知，版本由各自清单和锁文件确定。

媒体网络层使用 reqwest 的 blocking 客户端和 rustls；命令解析、序列化、文件锁、哈希等依赖以 Cargo 清单为准。npm 薄启动器负责运行匹配平台的原生程序。源码许可不改变依赖的许可要求。

服务地址和模型由本机 `.env` 选定。服务账户、计费、模型权限、内容规则和品牌权利遵循各服务自己的条款，与本项目源码许可独立。默认模板是配置示例，不表示服务兼容性、授权关系或效果承诺。

实际 `.env` 仅用于本地运行，发布包只含空 Key 的 `.env-sample`。不将用户凭证、生成任务或媒体证据打入源码或 npm 包。
