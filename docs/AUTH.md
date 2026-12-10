# 0.2.1 云端登录

0.2.1本地与四平台CI已通过，npm五包发布、注册表核对和真实在线安装验收均已通过。用户本人真实Device Flow登录、.ai→.com→.ai刷新验签/audience和RT轮换持久化已通过；未执行真实logout撤销或受保护业务API调用，用户会话继续保留。

## Native 公共客户端

云端采用第一方 Native Device Flow。客户端没有 App Secret。全局 `appHome/.env` 保存公开参数：

```dotenv
BMCLI_LOGTO_ENDPOINT=https://oss.mokeaigc.ai
BMCLI_LOGTO_CLIENT_ID=999laljqgfahhh7wi1sns
BMCLI_LOGTO_RESOURCE="https://www.mokeaigc.ai/mcp https://www.mokeaigc.com/mcp"
```

发现地址为 [OIDC 元数据](https://oss.mokeaigc.ai/oidc/.well-known/openid-configuration)，issuer 为 `https://oss.mokeaigc.ai/oidc`，device authorization 地址为 `https://oss.mokeaigc.ai/oidc/device/auth`。Client ID 与 resource 是公开标识，真实访问和刷新令牌存入全局 SQLite 会话库。

媒体服务 API Key 与云端会话是独立凭证。云登录成功不代表媒体账户有额度或某模型可用。

## 命令

```sh
bmcli auth login
bmcli auth status --json
bmcli auth refresh
bmcli auth logout
```

`login` 请求设备授权，由用户在浏览器完成验证。`--no-browser` 关闭自动打开浏览器，按终端提供的验证信息操作。状态查询仅查看本地脱敏状态，不发出登录请求。

| 命令 | 可选参数 |
| --- | --- |
| `auth login` | `--endpoint URL`、`--client-id ID`、可重复 `--resource URL`、可重复 `--scope NAME`、`--timeout SECONDS`、`--no-browser` |
| `auth status` | 全局 `--json` 输出脱敏本地状态 |
| `auth refresh` | `--resource URL`，单个目标资源 |
| `auth logout` | `--local-only` |

不要把令牌、设备内部凭证、Key 或 App Secret 放进命令参数、聊天和公共文档。浏览器登录属于用户授权步骤，MCP 不自动弹出登录引导。

## 两个 resource

默认登录请求两个配置中的 resource，先取得第一个 resource 的 access token。访问另一资源时需要对应 audience 的 token，例如：

```sh
bmcli auth refresh --resource https://www.mokeaigc.com/mcp
```

每次取得 token 都按目标资源验证 JWT audience，不把同一个 access token 复用于另一 resource。多 resource 不是共享同一 audience 的承诺。

## 退出与本地存储

默认 `logout` 尝试撤销 refresh token；撤销失败时明确报告，不能声称已完成远端退出。`--local-only` 仅清除本地会话。

会话持久化位于 `dataRoot/bmcli.sqlite3`，与功能级 `--data-dir` 无关。数据库及其备份可能含敏感令牌，不能纳入 Git、npm 或发行包。状态和 JSON 输出不回传原始令牌。

数据库检查、升级、备份和恢复见 [DATABASE.md](DATABASE.md)。配置层级见 [CONFIGURATION.md](CONFIGURATION.md)。本次授权scope仅openid/profile/offline_access，不能将登录成功当作业务权限验证。完整证据见源码中的 `docs/TESTING.md`。
