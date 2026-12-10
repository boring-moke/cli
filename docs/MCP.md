# 0.2.1 MCP stdio 接入

**0.2.1本地及四平台CI通过，npm五包发布、注册表核对和真实在线安装验收均已通过。** 五媒体工具、配置层级、异cwd发现、SQLite和隔离未登录状态已通过CI产物离线安装smoke；真实用户登录/资源刷新另有验证，未调用受保护业务API。

## 启动与配置

使用0.2.1：

```json
{
  "mcpServers": {
    "boring-moke": {
      "command": "npx",
      "args": ["--yes", "--package", "boring-moke-cli@0.2.1", "bmcli", "ig", "mcp"]
    }
  }
}
```

npm 需要 Node.js22+。全局安装可使用 command bmcli、args ["ig","mcp"]；Windows 部分客户端需要 npx.cmd 或原生 EXE 绝对路径。客户端配置格式和位置以自身说明为准。

默认使用 appHome/.env 中的 env/data 两根，再按每次工具对应动作合并功能与动作配置。MCP 不运行交互引导，缺配置返回可操作信息。人工可预先 `bmcli setup` 和 `bmcli ig config set-key`。

显式独立文件示例：

```json
{
  "mcpServers": {
    "boring-moke": {
      "command": "D:\\projects\\BoringMokeCli\\bmcli.exe",
      "args": ["ig", "mcp", "--env-file", "D:\\projects\\BoringMokeCli\\.env"]
    }
  }
}
```

只有用户选择单文件模式才传该选项，服务把绝对路径交给子 CLI；此模式不合并动作覆盖。默认层级模式不压平成 --env-file。参考图仍建议同机绝对路径。

## 五工具

| 工具 | 必填 | 可选 |
| --- | --- | --- |
| generate_images | request_id,prompt | n,size,quality,format |
| edit_images | request_id,prompt,images | mask,n,size,quality |
| generate_images_batch | request_id,jobs | concurrency |
| generate_video | request_id,model,prompt | seconds,size,input_reference |
| generate_videos | request_id,jobs | concurrency |

request_id 始终必填，单任务最长100位、批次90位，使用ASCII字母/数字/下划线/连字符。批次最多20项，并发最大3。图片模型来自有效配置，视频模型明确传入。提示词临时文件由服务管理。

## 结果与会话

content[0].text 是结果 JSON，非零退出码包含部分失败均标记 isError，成功项保留。artifacts.path 属于服务电脑，不自动上传附件。所有媒体请求共享功能级索引，动作输出分目录保存。

云登录通过显式 root auth 命令完成，不新增隐藏浏览器交互或媒体工具中的登录步骤。全局 SQLite 会话独立于媒体 --data-dir。API Key 与云token不同用途，不写在MCP客户端配置中。

断线后复用原工具、ID和参数，或同机 CLI resume；保持原配置模式与数据位置。未知 POST 不自动换 ID 重提。

## 协议边界

逐行 UTF-8 JSON-RPC，输入最大1MiB，stdout只写协议，stderr写日志。支持 initialize/ping/tools/list/tools/call；四版本标识为2024-11-05、2025-03-26、2025-06-18、2025-11-25，以协商返回为准。

同连接顺序执行，长调用期间后续请求和通知排队，无ID通知忽略，没有即时协议取消。同步HTTP可能延迟本地中断，不承诺远端取消或退款。入口为本机stdio，不是HTTP/SSE。

目录与覆盖见 [CONFIGURATION.md](CONFIGURATION.md)，云登录见 [AUTH.md](AUTH.md)，数据库见 [DATABASE.md](DATABASE.md)。测试报告记录0.2.1完整发布、注册表和安装验收，并保留0.2.0验收。
