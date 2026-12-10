//! Newline-delimited stdio MCP adapter. Media execution stays in the native CLI.
//! Requests run serially; cancellation notifications are intentionally not advertised.
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value, json};
use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::NamedTempFile;

const MAX_LINE: usize = 1024 * 1024;
const VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
const IMAGE_FIELDS: &[&str] = &["prompt", "n", "size", "quality", "format"];
const EDIT_FIELDS: &[&str] = &["prompt", "images", "mask", "n", "size", "quality"];
const VIDEO_FIELDS: &[&str] = &["model", "prompt", "seconds", "size", "input_reference"];

fn string(description: &str) -> Value {
    json!({"type":"string","description":description})
}
fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn image_properties() -> Value {
    json!({
        "prompt":{"type":"string","minLength":1,"maxLength":32000,"description":"图像提示词或编辑指令"},
        "n":{"type":"integer","minimum":1,"maximum":10,"default":1},
        "size":string("auto 或 宽x高；边长为16倍数，最大3840，比例≤3:1，总像素655360–8294400"),
        "quality":{"type":"string","enum":["auto","low","medium","high"]},
        "format":{"type":"string","enum":["png","jpeg","webp"],"description":"仅图片生成支持"}
    })
}
fn edit_properties() -> Value {
    let mut properties = image_properties();
    properties.as_object_mut().unwrap().remove("format");
    properties["images"] = json!({"type":"array","minItems":1,"maxItems":16,"items":string("PNG/JPEG/WebP 图片绝对路径或 HTTPS URL，单张小于25MB")});
    properties["mask"] =
        string("可选PNG蒙版绝对路径或HTTPS URL，小于4MB，与首图同尺寸；透明区为编辑区");
    properties
}
fn video_properties() -> Value {
    json!({
        "model":string("账户支持的视频模型名称；必须明确提供，不能使用图片模型"),
        "prompt":{"type":"string","minLength":1,"maxLength":32000,"description":"视频提示词"},
        "seconds":{"type":"string","pattern":"^[1-9][0-9]*$","description":"模型支持的时长，正整数字符串，例如8"},
        "size":string("模型支持的尺寸，例如1280x720或720x1280"),
        "input_reference":string("可选参考图片绝对路径或HTTPS URL，小于25MB")
    })
}
fn definition(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    batch: bool,
) -> Value {
    let mut props = if batch {
        json!({"concurrency":{"type":"integer","minimum":1,"maximum":3,"default":3},"jobs":{"type":"array","minItems":1,"maxItems":20,"items":object(properties,required)}})
    } else {
        properties
    };
    props["request_id"] = json!({"type":"string","minLength":1,"maxLength":if batch{90}else{100},"pattern":"^[A-Za-z0-9_-]+$","description":"必填稳定任务ID。由助手为新任务创建；断线、超时或保存失败后重试必须复用同一ID和原参数，防止重复计费。新创作才更换。"});
    let mut mandatory = vec!["request_id"];
    if batch {
        mandatory.push("jobs");
    } else {
        mandatory.extend_from_slice(required);
    }
    json!({"name":name,"description":description,"inputSchema":object(props,&mandatory),"annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":true}})
}
fn definitions() -> Vec<Value> {
    vec![
        definition(
            "generate_images",
            "生成图片并等待保存到本机。会使用账户额度；重试须复用request_id。返回artifacts.path是MCP服务器所在电脑的文件。",
            image_properties(),
            &["prompt"],
            false,
        ),
        definition(
            "edit_images",
            "编辑一张或多张图片，可选PNG蒙版，等待本地文件。会产生费用；重试须复用request_id。",
            edit_properties(),
            &["prompt", "images"],
            false,
        ),
        definition(
            "generate_images_batch",
            "并发生成不同提示词图片，最多20项、并发1–3，按输入顺序返回并保留单项错误。会产生费用；重试须复用request_id。",
            image_properties(),
            &["prompt"],
            true,
        ),
        definition(
            "generate_video",
            "用明确指定的视频模型生成并等待本地视频；内部查询进度。会产生费用；重试须复用request_id。",
            video_properties(),
            &["model", "prompt"],
            false,
        ),
        definition(
            "generate_videos",
            "并发生成多个视频并等待完成，最多20项、并发1–3，按输入顺序返回。会产生费用；重试须复用request_id。",
            video_properties(),
            &["model", "prompt"],
            true,
        ),
    ]
}

struct Tool {
    kind: &'static str,
    operation: &'static str,
    batch: bool,
    fields: &'static [&'static str],
}
fn tool(name: &str) -> Option<Tool> {
    let (kind, operation, batch, fields) = match name {
        "generate_images" => ("image", "generate", false, IMAGE_FIELDS),
        "edit_images" => ("edit", "edit", false, EDIT_FIELDS),
        "generate_images_batch" => ("image", "batch", true, IMAGE_FIELDS),
        "generate_video" => ("video", "video", false, VIDEO_FIELDS),
        "generate_videos" => ("video", "video-batch", true, VIDEO_FIELDS),
        _ => return None,
    };
    Some(Tool {
        kind,
        operation,
        batch,
        fields,
    })
}
fn only_fields(object: &Map<String, Value>, allowed: &[&str]) -> Result<()> {
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        bail!("Unsupported parameter: {key}");
    }
    Ok(())
}
fn check_reference(value: &str) -> Result<()> {
    if value.to_ascii_lowercase().starts_with("https://") {
        let url = url::Url::parse(value).context("Invalid HTTPS reference")?;
        let authority = value
            .split_once("://")
            .map(|(_, tail)| tail.split(['/', '?', '#']).next().unwrap_or(""));
        if url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || authority.is_some_and(|s| s.contains('@'))
        {
            bail!("HTTPS reference must not contain credentials");
        }
    } else if !Path::new(value).is_absolute() {
        bail!("Local references must use absolute paths; remote references require HTTPS");
    }
    Ok(())
}
fn validate_job(tool: &Tool, input: &Value) -> Result<()> {
    let object = input.as_object().context("Each job must be an object")?;
    only_fields(object, tool.fields)?;
    // Image tools do not accept a model argument; the native configuration selects it.
    crate::media::validate(tool.kind, input, "gpt-image-2-c")?;
    if let Some(images) = input.get("images").and_then(Value::as_array) {
        for image in images {
            check_reference(image.as_str().context("Invalid image reference")?)?;
        }
    }
    for key in ["mask", "input_reference"] {
        if let Some(value) = input.get(key).and_then(Value::as_str) {
            check_reference(value)?;
        }
    }
    Ok(())
}
struct PreparedCall {
    args: Vec<OsString>,
    _files: Vec<NamedTempFile>,
}
fn temp_input(bytes: &[u8], suffix: &str) -> Result<NamedTempFile> {
    let mut file = tempfile::Builder::new()
        .prefix("bmcli-mcp-")
        .suffix(suffix)
        .tempfile()?;
    file.write_all(bytes)?;
    file.flush()?;
    Ok(file)
}
fn prepare(tool: &Tool, arguments: &Value, data_dir: Option<&Path>) -> Result<PreparedCall> {
    let object = arguments
        .as_object()
        .context("Tool arguments must be an object")?;
    let allowed = if tool.batch {
        vec!["request_id", "jobs", "concurrency"]
    } else {
        let mut fields = tool.fields.to_vec();
        fields.push("request_id");
        fields
    };
    only_fields(object, &allowed)?;
    let id = arguments
        .get("request_id")
        .and_then(Value::as_str)
        .context("request_id is required and must be text")?;
    if id.is_empty()
        || id.len() > if tool.batch { 90 } else { 100 }
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        bail!(
            "request_id must contain 1–{} ASCII letters, digits, underscores or hyphens",
            if tool.batch { 90 } else { 100 }
        );
    }
    let mut args = vec![
        OsString::from("ig"),
        tool.operation.into(),
        "--request-id".into(),
        id.into(),
        "--json".into(),
    ];
    if let Some(dir) = data_dir {
        args.push("--data-dir".into());
        args.push(dir.as_os_str().to_owned());
    }
    let mut files = Vec::new();
    if tool.batch {
        let jobs = arguments
            .get("jobs")
            .and_then(Value::as_array)
            .context("jobs must be an array")?;
        if jobs.is_empty() || jobs.len() > 20 {
            bail!("jobs must contain 1–20 entries");
        }
        for job in jobs {
            validate_job(tool, job)?;
        }
        let concurrency = match arguments.get("concurrency") {
            None => 3,
            Some(value) => value
                .as_u64()
                .filter(|n| (1..=3).contains(n))
                .context("concurrency must be an integer between 1 and 3")?,
        };
        let file = temp_input(&serde_json::to_vec(&json!({"jobs":jobs}))?, ".json")?;
        args.extend([
            OsString::from("--file"),
            file.path().as_os_str().to_owned(),
            "--concurrency".into(),
            concurrency.to_string().into(),
        ]);
        files.push(file);
    } else {
        let mut input = object.clone();
        input.remove("request_id");
        let input = Value::Object(input);
        validate_job(tool, &input)?;
        let prompt = input["prompt"].as_str().context("prompt must be text")?;
        let file = temp_input(prompt.as_bytes(), ".txt")?;
        args.extend([
            OsString::from("--prompt-file"),
            file.path().as_os_str().to_owned(),
        ]);
        files.push(file);
        for key in ["n", "size", "quality", "format", "model", "seconds"] {
            if let Some(value) = input.get(key) {
                let value = if let Some(text) = value.as_str() {
                    text.to_owned()
                } else {
                    value.to_string()
                };
                args.extend([format!("--{key}").into(), value.into()]);
            }
        }
        if let Some(images) = input.get("images").and_then(Value::as_array) {
            for image in images {
                args.extend([OsString::from("--image"), image.as_str().unwrap().into()]);
            }
        }
        if let Some(mask) = input.get("mask").and_then(Value::as_str) {
            args.extend([OsString::from("--mask"), mask.into()]);
        }
        if let Some(reference) = input.get("input_reference").and_then(Value::as_str) {
            args.extend([OsString::from("--reference"), reference.into()]);
        }
    }
    Ok(PreparedCall {
        args,
        _files: files,
    })
}

struct CliResult {
    exit_code: i32,
    value: Value,
}
fn execute(current_exe: &Path, args: &[OsString]) -> Result<CliResult> {
    let mut child = Command::new(current_exe);
    child
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x08000000);
    }
    let output = child.output().context("Cannot start the native CLI")?;
    let value: Value = serde_json::from_slice(&output.stdout)
        .context("Native CLI did not return one JSON object")?;
    if !value.is_object() {
        bail!("Native CLI result must be one JSON object");
    }
    Ok(CliResult {
        exit_code: output.status.code().unwrap_or(1),
        value,
    })
}
fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}
fn dispatch(
    message: &Value,
    data_dir: Option<&Path>,
    run: &mut impl FnMut(&[OsString]) -> Result<CliResult>,
) -> Option<Value> {
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    if !message.is_object()
        || message.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || message.get("method").and_then(Value::as_str).is_none()
        || !(id.is_null() || id.is_string() || id.is_number())
    {
        return Some(rpc_error(
            if id.is_string() || id.is_number() {
                id
            } else {
                Value::Null
            },
            -32600,
            "Invalid Request",
        ));
    }
    // Notifications must never execute paid work, even when they name tools/call.
    message.get("id")?;
    let method = message["method"].as_str().unwrap();
    let empty = json!({});
    let params = message.get("params").unwrap_or(&empty);
    if !params.is_object() {
        return Some(rpc_error(id, -32602, "params must be an object"));
    }
    let result = match method {
        "initialize" => {
            let Some(version) = params.get("protocolVersion").and_then(Value::as_str) else {
                return Some(rpc_error(id, -32602, "protocolVersion is required"));
            };
            let version = if VERSIONS.contains(&version) {
                version
            } else {
                VERSIONS[3]
            };
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"boring-moke-cli","version":env!("CARGO_PKG_VERSION")},"instructions":"Media tools use account credits. Always provide a stable request_id and reuse it with identical arguments after interruptions. Files are saved on this server's computer. This stdio server processes requests serially; cancellation notifications do not cancel local or remote work."})
        }
        "ping" => json!({}),
        "tools/list" => {
            if params.as_object().unwrap().keys().any(|key| key != "_meta") {
                return Some(rpc_error(
                    id,
                    -32602,
                    "This server has one complete tool list; no cursor is accepted",
                ));
            }
            json!({"tools":definitions()})
        }
        "tools/call" => {
            if let Err(error) =
                only_fields(params.as_object().unwrap(), &["name", "arguments", "_meta"])
            {
                return Some(rpc_error(id, -32602, &error.to_string()));
            }
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(rpc_error(id, -32602, "Tool name is required"));
            };
            let Some(tool) = tool(name) else {
                return Some(rpc_error(id, -32602, "Unknown tool"));
            };
            let arguments = params.get("arguments").unwrap_or(&empty);
            let prepared = match prepare(&tool, arguments, data_dir) {
                Ok(value) => value,
                Err(error) => return Some(rpc_error(id, -32602, &error.to_string())),
            };
            let result = match run(&prepared.args) {
                Ok(result) => result,
                Err(_) => {
                    eprintln!(
                        "MCP: native CLI execution failed; retry with the same request_id after checking local installation."
                    );
                    CliResult {
                        exit_code: 1,
                        value: json!({"status":"failed","request_id":arguments["request_id"],"error":{"code":"CLI_EXECUTION_FAILED","message":"Cannot execute the native CLI or read its JSON result. Check the installation; retry with the same request_id and original arguments."}}),
                    }
                }
            };
            json!({"content":[{"type":"text","text":result.value.to_string()}],"isError":result.exit_code!=0})
        }
        _ => return Some(rpc_error(id, -32601, "Method not found")),
    };
    Some(rpc_result(id, result))
}

enum InputLine {
    Bytes(Vec<u8>),
    TooLarge,
}
fn bounded_line(reader: &mut impl BufRead) -> std::io::Result<Option<InputLine>> {
    let mut bytes = Vec::new();
    let mut too_large = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(if bytes.is_empty() && !too_large {
                None
            } else if too_large {
                Some(InputLine::TooLarge)
            } else {
                Some(InputLine::Bytes(bytes))
            });
        }
        let count = available
            .iter()
            .position(|b| *b == b'\n')
            .map(|index| index + 1)
            .unwrap_or(available.len());
        let finished = available[count - 1] == b'\n';
        if !too_large {
            if bytes.len() + count > MAX_LINE {
                too_large = true;
                bytes.clear();
            } else {
                bytes.extend_from_slice(&available[..count]);
            }
        }
        reader.consume(count);
        if finished {
            return Ok(Some(if too_large {
                InputLine::TooLarge
            } else {
                InputLine::Bytes(bytes)
            }));
        }
    }
}
fn serve_io(
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    data_dir: Option<&Path>,
    mut run: impl FnMut(&[OsString]) -> Result<CliResult>,
) -> Result<()> {
    while let Some(line) = bounded_line(reader)? {
        let response = match line {
            InputLine::TooLarge => Some(rpc_error(
                Value::Null,
                -32600,
                "Message exceeds the 1 MiB line limit",
            )),
            InputLine::Bytes(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                Ok(message) => dispatch(&message, data_dir, &mut run),
                Err(_) => Some(rpc_error(Value::Null, -32700, "Parse error")),
            },
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut *writer, &response)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}

pub fn serve(current_exe: &Path, data_dir: Option<&Path>, env_file: Option<&Path>) -> Result<()> {
    if !current_exe.is_absolute() {
        return Err(anyhow!("Native executable path must be absolute"));
    }
    let cwd = std::env::current_dir()?;
    let env_file = env_file
        .map(|path| {
            if path.is_absolute() {
                path.to_owned()
            } else {
                cwd.join(path)
            }
        })
        .unwrap_or_else(|| cwd.join(".env"));
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve_io(&mut stdin.lock(), &mut stdout.lock(), data_dir, |args| {
        let mut args = args.to_vec();
        args.push("--env-file".into());
        args.push(env_file.as_os_str().to_owned());
        execute(current_exe, &args)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(method: &str, params: Value) -> Value {
        json!({"jsonrpc":"2.0","id":"request-1","method":method,"params":params})
    }
    fn no_cli(_: &[OsString]) -> Result<CliResult> {
        panic!("must not launch CLI")
    }
    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect()
    }
    #[test]
    fn initialize_negotiates_and_preserves_ids() {
        for version in VERSIONS {
            let response = dispatch(
                &request("initialize", json!({"protocolVersion":version})),
                None,
                &mut no_cli,
            )
            .unwrap();
            assert_eq!(response["id"], "request-1");
            assert_eq!(response["result"]["protocolVersion"], version);
            assert!(response["result"]["capabilities"].get("tasks").is_none());
        }
        let mut q = request("ping", json!({}));
        q["id"] = json!(1234567890123456789u64);
        assert_eq!(dispatch(&q, None, &mut no_cli).unwrap()["id"], q["id"]);
    }
    #[test]
    fn notifications_never_execute_paid_tools() {
        let q = json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"generate_images","arguments":{"request_id":"notification","prompt":"cat"}}});
        assert!(dispatch(&q, None, &mut no_cli).is_none());
    }
    #[test]
    fn lists_five_tools_with_stable_ids_and_closed_schemas() {
        let r = dispatch(&request("tools/list", json!({})), None, &mut no_cli).unwrap();
        let tools = r["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 5);
        for tool in tools {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
            assert!(
                tool["inputSchema"]["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("request_id"))
            );
        }
    }
    #[test]
    fn missing_ids_unknown_arguments_and_invalid_jobs_do_not_launch() {
        for args in [
            json!({"prompt":"cat"}),
            json!({"request_id":"stable","prompt":"cat","api_key":"secret"}),
            json!({"request_id":"../escape","prompt":"cat"}),
        ] {
            let r = dispatch(
                &request(
                    "tools/call",
                    json!({"name":"generate_images","arguments":args}),
                ),
                None,
                &mut no_cli,
            )
            .unwrap();
            assert_eq!(r["error"]["code"], -32602);
        }
        let r=dispatch(&request("tools/call",json!({"name":"generate_videos","arguments":{"request_id":"batch","jobs":[{"model":"veo","prompt":"a","unexpected":true}]}})),None,&mut no_cli).unwrap();
        assert_eq!(r["error"]["code"], -32602);
    }
    #[test]
    fn prompt_uses_private_tempfile_and_subprocess_result_is_direct_json() {
        let prompt = "中".repeat(32000);
        let q = request(
            "tools/call",
            json!({"name":"generate_images","arguments":{"request_id":"stable","prompt":prompt,"n":2}}),
        );
        let mut run = |args: &[OsString]| {
            let args = strings(args);
            assert_eq!(&args[..2], ["ig", "generate"]);
            assert!(!args.iter().any(|arg| arg == &prompt));
            let index = args.iter().position(|arg| arg == "--prompt-file").unwrap();
            assert_eq!(std::fs::read_to_string(&args[index + 1]).unwrap(), prompt);
            assert_eq!(
                args[args.iter().position(|arg| arg == "--data-dir").unwrap() + 1],
                "custom-data"
            );
            Ok(CliResult {
                exit_code: 0,
                value: json!({"status":"completed","artifacts":[{"path":"same-machine.png"}]}),
            })
        };
        let response = dispatch(&q, Some(Path::new("custom-data")), &mut run).unwrap();
        assert_eq!(response["result"]["isError"], false);
        let content: Value =
            serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(content["artifacts"][0]["path"], "same-machine.png");
        assert!(content.get("exit_code").is_none());
    }
    #[test]
    fn batch_uses_json_file_and_preserves_partial_results() {
        let q = request(
            "tools/call",
            json!({"name":"generate_images_batch","arguments":{"request_id":"batch","concurrency":2,"jobs":[{"prompt":"first"},{"prompt":"second"}]}}),
        );
        let mut run = |args: &[OsString]| {
            let args = strings(args);
            assert_eq!(&args[..2], ["ig", "batch"]);
            let index = args.iter().position(|arg| arg == "--file").unwrap();
            let file: Value =
                serde_json::from_slice(&std::fs::read(&args[index + 1]).unwrap()).unwrap();
            assert_eq!(file["jobs"][1]["prompt"], "second");
            assert_eq!(
                args[args.iter().position(|arg| arg == "--concurrency").unwrap() + 1],
                "2"
            );
            Ok(CliResult {
                exit_code: 3,
                value: json!({"status":"partial","succeeded":1,"failed":1}),
            })
        };
        let r = dispatch(&q, None, &mut run).unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("partial")
        );
    }
    #[test]
    fn edit_and_video_translate_reference_flags() {
        let image = if cfg!(windows) {
            "C:\\media\\input.png"
        } else {
            "/media/input.png"
        };
        for (name, args, operation, flag) in [
            (
                "edit_images",
                json!({"request_id":"edit","prompt":"green","images":[image]}),
                "edit",
                "--image",
            ),
            (
                "generate_video",
                json!({"request_id":"video","prompt":"move","model":"veo","seconds":"8","input_reference":image}),
                "video",
                "--reference",
            ),
        ] {
            let mut run = |argv: &[OsString]| {
                let argv = strings(argv);
                assert_eq!(argv[1], operation);
                assert_eq!(
                    argv[argv.iter().position(|arg| arg == flag).unwrap() + 1],
                    image
                );
                Ok(CliResult {
                    exit_code: 1,
                    value: json!({"status":"failed","error":{"code":"DUMMY_TEST"}}),
                })
            };
            let r = dispatch(
                &request("tools/call", json!({"name":name,"arguments":args})),
                None,
                &mut run,
            )
            .unwrap();
            assert_eq!(r["result"]["isError"], true);
        }
    }
    #[test]
    fn protocol_errors_and_oversized_lines_recover_for_next_request() {
        let mut input = b"{bad}\n[]\n".to_vec();
        input.extend(vec![b'x'; MAX_LINE + 1]);
        input.push(b'\n');
        input.extend(serde_json::to_vec(&request("ping", json!({}))).unwrap());
        input.push(b'\n');
        let mut output = Vec::new();
        serve_io(&mut std::io::Cursor::new(input), &mut output, None, no_cli).unwrap();
        let lines = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["error"]["code"], -32700);
        assert_eq!(lines[1]["error"]["code"], -32600);
        assert_eq!(lines[2]["error"]["code"], -32600);
        assert_eq!(lines[3]["result"], json!({}));
    }
    #[test]
    fn invalid_request_ids_and_unknown_methods_are_rejected() {
        let mut q = request("ping", json!({}));
        q["id"] = json!({"invalid":true});
        assert_eq!(
            dispatch(&q, None, &mut no_cli).unwrap()["error"]["code"],
            -32600
        );
        assert_eq!(
            dispatch(&request("unknown", json!({})), None, &mut no_cli).unwrap()["error"]["code"],
            -32601
        );
    }
}
