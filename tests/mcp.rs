use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const SHORT: &str = env!("CARGO_BIN_EXE_bmcli");
const LONG: &str = env!("CARGO_BIN_EXE_boring-moke-cli");
const TOOL_NAMES: [&str; 5] = [
    "edit_images",
    "generate_images",
    "generate_images_batch",
    "generate_video",
    "generate_videos",
];

struct Response {
    code: i32,
    messages: Vec<Value>,
    stderr: String,
}
struct Fixture {
    directory: TempDir,
}
impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            directory: tempfile::Builder::new()
                .prefix("bmcli-mcp-offline-")
                .tempdir()
                .unwrap(),
        };
        let file = fixture.default_env_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "BMCLI_BASE_URL=https://api.example.test\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=gpt-image-2-c\nBMCLI_DATA_DIR=data\n").unwrap();
        fixture
    }
    fn config_home(&self) -> PathBuf {
        #[cfg(unix)]
        let root = std::fs::canonicalize(self.directory.path()).unwrap();
        #[cfg(not(unix))]
        let root = self.directory.path().to_path_buf();
        root.join("user-config")
    }
    fn default_env_file(&self) -> PathBuf {
        let home = self.config_home();
        #[cfg(target_os = "macos")]
        let home = home.join("Library/Application Support");
        home.join("boring-moke-cli/env/image-generator/.env")
    }
    fn run(&self, binary: &str, feature: &str, lines: Vec<String>) -> Response {
        self.run_in(binary, feature, lines, self.directory.path(), None)
    }
    fn run_in(
        &self,
        binary: &str,
        feature: &str,
        lines: Vec<String>,
        cwd: &Path,
        env_file: Option<&Path>,
    ) -> Response {
        let mut command = Command::new(binary);
        command
            .args([feature, "mcp"])
            .current_dir(cwd)
            .env("APPDATA", self.config_home())
            .env("XDG_CONFIG_HOME", self.config_home())
            .env("HOME", self.config_home())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(file) = env_file {
            command.arg("--env-file").arg(file);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command.spawn().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let output_reader = thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).unwrap();
            bytes
        });
        let error_reader = thread::spawn(move || {
            let mut bytes = Vec::new();
            stderr.read_to_end(&mut bytes).unwrap();
            bytes
        });
        {
            let mut input = child.stdin.take().unwrap();
            for line in lines {
                writeln!(input, "{line}").unwrap();
            }
        }
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if started.elapsed() > Duration::from_secs(15) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("MCP process failed to finish after stdin EOF");
            }
            thread::sleep(Duration::from_millis(10));
        };
        let output = String::from_utf8(output_reader.join().unwrap()).unwrap();
        let stderr = String::from_utf8(error_reader.join().unwrap()).unwrap();
        let messages = output
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let value: Value = serde_json::from_str(line).unwrap_or_else(|error| {
                    panic!("MCP stdout must contain one JSON object per line: {error}: {line}")
                });
                assert!(value.is_object());
                assert_eq!(value["jsonrpc"], "2.0");
                value
            })
            .collect();
        Response {
            code: status.code().unwrap_or(-1),
            messages,
            stderr,
        }
    }
    fn assert_no_tasks(&self) {
        assert!(
            !self
                .default_env_file()
                .parent()
                .unwrap()
                .join("data/requests")
                .exists()
        );
        assert!(!self.directory.path().join("data/requests").exists());
    }
}
fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string()
}
fn tool(id: u64, name: &str, arguments: Value) -> String {
    request(id, "tools/call", json!({"name":name,"arguments":arguments}))
}
fn initialized() -> String {
    request(
        1,
        "initialize",
        json!({"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"offline-integration-test","version":"1"}}),
    )
}
fn success(response: &Response) {
    assert_eq!(response.code, 0, "{}", response.stderr);
}

#[test]
fn default_mcp_children_read_secondary_overrides_instead_of_flattening_the_feature_file() {
    let f = Fixture::new();
    let primary = f.default_env_file();
    std::fs::write(&primary,"BMCLI_BASE_URL=not-a-url\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=gpt-image-2-c\nBMCLI_DATA_DIR=data\n").unwrap();
    let secondary = primary.parent().unwrap().join("generate/.env");
    std::fs::create_dir_all(secondary.parent().unwrap()).unwrap();
    std::fs::write(
        &secondary,
        "BMCLI_BASE_URL=https://secondary.example.test\n",
    )
    .unwrap();
    let response = f.run(
        SHORT,
        "ig",
        vec![tool(
            1,
            "generate_images",
            json!({"request_id":"layered-env","prompt":"cat"}),
        )],
    );
    success(&response);
    assert_eq!(response.messages[0]["result"]["isError"], true);
    let text = response.messages[0]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let error: Value = serde_json::from_str(text).unwrap();
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("BMCLI_API_KEY")
    );
    assert!(!text.contains("API URL"));
    f.assert_no_tasks();
}

#[test]
fn native_mcp_initialization_and_ping_work_through_both_binary_and_feature_aliases() {
    for (binary, feature) in [(SHORT, "ig"), (LONG, "image-generator")] {
        let f = Fixture::new();
        let response = f.run(
            binary,
            feature,
            vec![initialized(), request(2, "ping", json!({}))],
        );
        success(&response);
        assert_eq!(response.messages.len(), 2);
        assert_eq!(response.messages[0]["id"], 1);
        assert_eq!(
            response.messages[0]["result"]["protocolVersion"],
            "2024-11-05"
        );
        assert_eq!(
            response.messages[0]["result"]["serverInfo"]["name"],
            "boring-moke-cli"
        );
        assert!(response.messages[0]["result"]["serverInfo"]["version"].is_string());
        assert!(response.messages[0]["result"]["capabilities"]["tools"].is_object());
        assert_eq!(response.messages[1]["id"], 2);
        assert_eq!(response.messages[1]["result"], json!({}));
        assert!(response.stderr.is_empty());
        f.assert_no_tasks();
    }
}

#[test]
fn mcp_lists_exactly_five_described_tools_and_all_require_request_ids() {
    let f = Fixture::new();
    let response = f.run(SHORT, "ig", vec![request(1, "tools/list", json!({}))]);
    success(&response);
    let tools = response.messages[0]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    let mut names = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, TOOL_NAMES);
    for tool in tools {
        assert!(!tool["description"].as_str().unwrap().trim().is_empty());
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], false);
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .contains(&json!("request_id"))
        );
        assert_eq!(schema["properties"]["request_id"]["type"], "string");
        assert!(
            !schema["properties"]["request_id"]["description"]
                .as_str()
                .unwrap()
                .trim()
                .is_empty()
        );
    }
    f.assert_no_tasks();
}

#[test]
fn all_five_tools_reject_missing_request_ids_before_loading_keys_or_spawning_media_jobs() {
    let f = Fixture::new();
    let calls = vec![
        tool(1, "generate_images", json!({"prompt":"cat"})),
        tool(
            2,
            "edit_images",
            json!({"prompt":"blue","images":["missing.png"]}),
        ),
        tool(
            3,
            "generate_images_batch",
            json!({"jobs":[{"prompt":"cat"}]}),
        ),
        tool(
            4,
            "generate_video",
            json!({"prompt":"move","model":"veo_3_1"}),
        ),
        tool(
            5,
            "generate_videos",
            json!({"jobs":[{"prompt":"move","model":"veo_3_1"}]}),
        ),
    ];
    let response = f.run(SHORT, "ig", calls);
    success(&response);
    assert_eq!(response.messages.len(), 5);
    for message in response.messages {
        assert_eq!(message["error"]["code"], -32602);
        assert!(
            message["error"]["message"]
                .as_str()
                .unwrap()
                .contains("request_id")
        );
    }
    f.assert_no_tasks();
}

#[test]
fn missing_prompt_unknown_tool_arguments_and_unknown_tools_are_invalid_params() {
    let f = Fixture::new();
    let response = f.run(
        SHORT,
        "ig",
        vec![
            tool(1, "generate_images", json!({"request_id":"missing-prompt"})),
            tool(
                2,
                "generate_images",
                json!({"request_id":"unknown-field","prompt":"cat","unexpected":"value"}),
            ),
            tool(
                3,
                "not_a_tool",
                json!({"request_id":"unknown-tool","prompt":"cat"}),
            ),
        ],
    );
    success(&response);
    assert_eq!(response.messages.len(), 3);
    for message in response.messages {
        assert_eq!(message["error"]["code"], -32602);
        assert!(!message.to_string().contains("BMCLI_API_KEY"));
    }
    f.assert_no_tasks();
}

#[test]
fn valid_image_call_without_a_key_returns_a_structured_tool_error_and_never_submits() {
    let f = Fixture::new();
    let response = f.run(
        SHORT,
        "ig",
        vec![tool(
            9,
            "generate_images",
            json!({"request_id":"no-key","prompt":"cat"}),
        )],
    );
    success(&response);
    assert_eq!(response.messages.len(), 1);
    let message = &response.messages[0];
    assert_eq!(message["id"], 9);
    assert_eq!(message["result"]["isError"], true);
    let content = message["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), 1);
    assert_eq!(content[0]["type"], "text");
    let error: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["status"], "failed");
    assert_eq!(error["error"]["code"], "RUNTIME_ERROR");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("BMCLI_API_KEY")
    );
    f.assert_no_tasks();
}

#[test]
fn parse_errors_invalid_requests_and_unknown_methods_use_standard_jsonrpc_errors() {
    let f = Fixture::new();
    let response = f.run(
        SHORT,
        "ig",
        vec![
            "{".into(),
            json!({"jsonrpc":"1.0","id":2,"method":"ping"}).to_string(),
            request(3, "unsupported/method", json!({})),
        ],
    );
    success(&response);
    assert_eq!(response.messages.len(), 3);
    assert_eq!(response.messages[0]["id"], Value::Null);
    assert_eq!(response.messages[0]["error"]["code"], -32700);
    assert_eq!(response.messages[1]["error"]["code"], -32600);
    assert_eq!(response.messages[2]["id"], 3);
    assert_eq!(response.messages[2]["error"]["code"], -32601);
    f.assert_no_tasks();
}

#[test]
fn notifications_have_no_responses_and_tool_notifications_never_execute_a_job() {
    let f = Fixture::new();
    let response=f.run(SHORT,"image-generator",vec![
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
        json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"generate_images","arguments":{"request_id":"notification","prompt":"cat"}}}).to_string(),
        request(10,"ping",json!({})),
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":10}}).to_string(),
        request(11,"ping",json!({})),
    ]);
    success(&response);
    assert_eq!(response.messages.len(), 2);
    assert_eq!(response.messages[0]["id"], 10);
    assert_eq!(response.messages[1]["id"], 11);
    assert!(response.stderr.is_empty());
    f.assert_no_tasks();
}

#[test]
fn malformed_tool_params_and_unsafe_request_ids_are_rejected_without_creating_requests() {
    let f = Fixture::new();
    let response = f.run(
        SHORT,
        "ig",
        vec![
            request(
                1,
                "tools/call",
                json!({"name":"generate_images","arguments":[]}),
            ),
            tool(
                2,
                "generate_images",
                json!({"request_id":"../escape","prompt":"cat"}),
            ),
            tool(
                3,
                "generate_images",
                json!({"request_id":"","prompt":"cat"}),
            ),
        ],
    );
    success(&response);
    assert_eq!(response.messages.len(), 3);
    for message in response.messages {
        assert_eq!(message["error"]["code"], -32602);
    }
    f.assert_no_tasks();
}

#[test]
fn supported_protocol_versions_are_echoed_and_unknown_versions_negotiate_a_supported_version() {
    let f = Fixture::new();
    let versions = [
        "2024-11-05",
        "2025-03-26",
        "2025-06-18",
        "2025-11-25",
        "unknown",
    ];
    for (index, version) in versions.iter().enumerate() {
        let response = f.run(SHORT, "ig", vec![request(
            index as u64, "initialize", json!({"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"qa","version":"1"}}),
        )]);
        success(&response);
        assert_eq!(response.messages.len(), 1);
        assert_eq!(
            response.messages[0]["result"]["protocolVersion"],
            if index < 4 {
                versions[index]
            } else {
                "2025-11-25"
            }
        );
    }
}

#[test]
fn mcp_passes_an_explicit_env_file_to_its_native_child_from_another_cwd() {
    let f = Fixture::new();
    let selected_dir = f.directory.path().join("profile");
    let other_cwd = f.directory.path().join("other-cwd");
    std::fs::create_dir_all(&selected_dir).unwrap();
    std::fs::create_dir_all(&other_cwd).unwrap();
    let selected = selected_dir.join("selected.env");
    std::fs::write(&selected, "BMCLI_BASE_URL=https://selected.example.test\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=gpt-image-2-c\nBMCLI_DATA_DIR=selected-data\n").unwrap();
    // A child that silently returns to its default user configuration would report
    // an invalid API URL. The missing-key result therefore proves --env-file forwarding.
    std::fs::write(f.default_env_file(), "BMCLI_BASE_URL=not-a-url\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=gpt-image-2-c\nBMCLI_DATA_DIR=wrong-data\n").unwrap();
    std::fs::write(other_cwd.join(".env"), "BMCLI_BASE_URL=not-a-url\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=gpt-image-2-c\nBMCLI_DATA_DIR=wrong-data\n").unwrap();
    let response = f.run_in(
        SHORT,
        "ig",
        vec![tool(
            1,
            "generate_images",
            json!({"request_id":"selected-env","prompt":"cat"}),
        )],
        &other_cwd,
        Some(&selected),
    );
    success(&response);
    assert_eq!(response.messages.len(), 1);
    assert_eq!(response.messages[0]["result"]["isError"], true);
    let text = response.messages[0]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["error"]["code"], "RUNTIME_ERROR");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("BMCLI_API_KEY")
    );
    assert!(!selected_dir.join("selected-data/requests").exists());
    assert!(!other_cwd.join("wrong-data").exists());
}
