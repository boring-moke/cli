# 0.2.1 全局 SQLite 与维护

0.2.1数据库模块及四平台CI通过，Windows CI产物的schema2迁移/check smoke通过，真实用户会话库schema2、integrity ok。真实用户库的破坏性修复/恢复/清空未执行；npm五包发布、注册表核对和真实在线安装验收均已通过。

数据库固定为 `dataRoot/bmcli.sqlite3`，生命周期锁为 `bmcli.sqlite3.lock`。它保存全局会话和应用状态。功能 `--data-dir` 只影响媒体数据，不改变数据库位置。

## 命令

```sh
bmcli db status --json
bmcli db check --json
bmcli db migrate --json
bmcli db backup --json
bmcli db repair --json
```

| 命令 | 合同 |
| --- | --- |
| `db status` | 报告数据库状态和版本 |
| `db check` | 检查完整性与可用性，不把损坏伪装成正常 |
| `db migrate` | 在受保护流程内升级 schema，拒绝未来版本降级 |
| `db backup [--output PATH]` | 在线备份；显式目标必须为不存在的绝对文件路径 |
| `db repair` | 在保护原数据的前提下处理可修复问题；不能通过清空假称修复 |
| `db restore --from PATH` | 从指定备份恢复，保留恢复前状态 |
| `db clear --force` | 明确清空数据库会话和状态；保留配置、媒体与备份 |

清空需要 `--force`，会导致本地登录状态丢失，不代表完成远端 token 撤销。不可将其作为普通失败后的自动重试。数据库正被其他进程使用时，修复、恢复和清空需要取得独占生命周期锁；常规在线备份允许保留活动连接。

## Schema v2 升级

v1 → v2 为事务升级，增加会话的 `id_token` 与 `subject` 字段并保留原会话。升级前先制作私有备份。遇到高于当前实现的版本时拒绝降级或重写，`clear --force` 也不作为绕过未来版本保护的手段，应使用兼容程序处理。

## 备份与恢复边界

默认备份目录为 `dataRoot/backups/`，常规文件名形如 `bmcli-backup-<时间>-<UUID>.sqlite3`。升级前、修复前和恢复前分别使用 `bmcli-pre-v2-*`、`bmcli-pre-repair-*`、`bmcli-pre-restore-*`。

常规在线 SQLite 备份检查完整性。备份可能包含刷新令牌及身份信息，应按私有数据保存；不进入发布包，不承诺加密存储。

损坏数据库不能通过改名、清空或创建新库假称修复。恢复过程中可保留坏数据库及 WAL/SHM 的原始安全副本目录，该副本用于保留现场，不应称作通过完整性校验的有效备份。`restore` 应使用经过校验的备份。

`clear --force` 仅替换数据库并清理相关 WAL/SHM，不修改 env 配置、媒体或已有备份。MCP 和普通媒体恢复不会自动执行清空。

实际结果见完整源码中的 `docs/TESTING.md`。云登录流程见 [AUTH.md](AUTH.md)，目录布局见 [CONFIGURATION.md](CONFIGURATION.md)。
