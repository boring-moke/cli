use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

const SHORT: &str = env!("CARGO_BIN_EXE_bmcli");
const LONG: &str = env!("CARGO_BIN_EXE_boring-moke-cli");
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/a9sAAAAASUVORK5CYII=";

struct Fixture {
    dir: TempDir,
}
struct Response {
    code: i32,
    stdout: String,
    stderr: String,
}
impl Response {
    fn value(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|error| {
            panic!(
                "stdout must be a single JSON object: {error}\nstdout={}\nstderr={}",
                self.stdout, self.stderr
            )
        })
    }
}
impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            dir: tempfile::Builder::new()
                .prefix("bmcli-rust-offline-")
                .tempdir()
                .unwrap(),
        };
        fixture.set_key("");
        fixture
    }
    fn set_key(&self, key: &str) {
        self.write(".env", format!("BMCLI_BASE_URL=https://api.example.test\nBMCLI_API_KEY={key}\nBMCLI_IMAGE_MODEL=gpt-image-2\nBMCLI_DATA_DIR=data\n"));
    }
    fn config_home(&self) -> PathBuf {
        // macOS temp paths may use /var while child current_dir() reports
        // /private/var. Use the same physical root for cwd and expected paths.
        #[cfg(unix)]
        let root = fs::canonicalize(self.dir.path()).unwrap();
        #[cfg(not(unix))]
        let root = self.dir.path().to_path_buf();
        root.join("user-config")
    }
    fn path(&self, name: &str) -> PathBuf {
        let root = self.config_home();
        #[cfg(target_os = "macos")]
        let root = root.join("Library/Application Support");
        root.join("boring-moke-cli/env/image-generator").join(name)
    }
    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    fn image(&self, name: &str) {
        self.write(name, STANDARD.decode(PNG).unwrap());
    }
    fn command(&self, binary: &str, args: &[&str]) -> Command {
        let mut command = Command::new(binary);
        command.args(args).current_dir(self.path(""));
        command
            .env("APPDATA", self.config_home())
            .env("XDG_CONFIG_HOME", self.config_home())
            .env("HOME", self.config_home());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        command
    }
    fn run_binary(&self, binary: &str, args: &[&str]) -> Response {
        response(self.command(binary, args).output().unwrap())
    }
    fn run(&self, args: &[&str]) -> Response {
        self.run_binary(SHORT, args)
    }
    fn input(&self, args: &[&str], bytes: &[u8]) -> Response {
        let mut child = self
            .command(SHORT, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(bytes).unwrap();
        response(child.wait_with_output().unwrap())
    }
}
fn response(output: Output) -> Response {
    Response {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}
fn success(result: &Response) {
    assert_eq!(
        result.code, 0,
        "stdout={}\nstderr={}",
        result.stdout, result.stderr
    );
}
fn invalid(result: &Response) {
    assert_eq!(
        result.code, 2,
        "stdout={}\nstderr={}",
        result.stdout, result.stderr
    );
    let value = result.value();
    assert_eq!(value["status"], "failed");
    assert_eq!(value["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn startup_without_a_terminal_reports_missing_paths_without_creating_configuration() {
    let f = Fixture::new();
    fs::remove_file(f.path(".env")).unwrap();
    for args in [vec!["--json"], vec!["ig", "--json"]] {
        let result = f.run(&args);
        assert_eq!(result.code, 1);
        let value = result.value();
        assert_eq!(value["status"], "needs-configuration");
        assert_eq!(value["missing_env"], true);
        assert_eq!(value["next_command"], "bmcli setup");
        assert!(!f.path(".env").exists());
    }
    for args in [
        vec!["setup", "--json"],
        vec!["ig", "config", "setup", "--json"],
    ] {
        invalid(&f.run(&args));
        assert!(!f.path(".env").exists());
    }
}

#[test]
fn global_roots_are_persisted_once_and_used_from_unrelated_directories() {
    let f = Fixture::new();
    let env = f.path("custom env root");
    let data = f.path("custom data root");
    let initialized = f.run(&[
        "config",
        "init",
        "--env-root",
        env.to_str().unwrap(),
        "--data-root",
        data.to_str().unwrap(),
        "--json",
    ]);
    success(&initialized);
    let current = f.run(&["config", "show", "--json"]);
    success(&current);
    assert_eq!(
        Path::new(current.value()["env_root"].as_str().unwrap()),
        env
    );
    assert_eq!(
        Path::new(current.value()["data_root"].as_str().unwrap()),
        data
    );
    success(&f.run(&["ig", "config", "init", "--json"]));
    assert!(env.join("image-generator/.env").is_file());
    fs::create_dir_all(f.path("different-project")).unwrap();
    let result = response(
        f.command(SHORT, &["ig", "config", "show", "--json"])
            .current_dir(f.path("different-project"))
            .output()
            .unwrap(),
    );
    success(&result);
    assert_eq!(
        Path::new(result.value()["data_dir"].as_str().unwrap()),
        data.join("image-generator")
    );
    let repeated = f.run(&[
        "config",
        "init",
        "--env-root",
        "replacement",
        "--data-root",
        "replacement",
        "--json",
    ]);
    assert_ne!(repeated.code, 0);
    assert_eq!(
        f.run(&["config", "show", "--json"]).value()["env_root"],
        current.value()["env_root"]
    );
}

#[test]
fn secondary_configuration_is_inherited_and_resume_uses_the_original_operation_scope() {
    let f = Fixture::new();
    f.write(
        "generate/.env",
        "BMCLI_BASE_URL=https://secondary.example.test\nBMCLI_IMAGE_MODEL=secondary-model\n",
    );
    let show = f.run(&["ig", "config", "show", "--operation", "generate", "--json"]);
    success(&show);
    assert_eq!(show.value()["env_files"].as_array().unwrap().len(), 2);
    assert_eq!(show.value()["image_model"], "secondary-model");
    let preview = f.run(&[
        "ig",
        "generate",
        "--prompt",
        "cat",
        "--request-id",
        "scoped-resume",
        "--dry-run",
        "--json",
    ]);
    success(&preview);
    let manifest = preview.value()["manifest"].clone();
    assert_eq!(manifest["base_url"], "https://secondary.example.test");
    assert_eq!(manifest["image_model"], "secondary-model");
    assert_eq!(
        Path::new(manifest["output_dir"].as_str().unwrap()),
        f.path("data/generate/outputs")
    );
    f.write("data/requests/scoped-resume.json", manifest.to_string());
    let resumed = f.run(&["ig", "resume", "scoped-resume", "--dry-run", "--json"]);
    success(&resumed);
    assert_eq!(resumed.value()["manifest"], manifest);
    let explicit = f.run(&[
        "ig",
        "config",
        "show",
        "--env-file",
        f.path(".env").to_str().unwrap(),
        "--json",
    ]);
    success(&explicit);
    assert_eq!(explicit.value()["base_url"], "https://api.example.test");
}

#[test]
fn secondary_key_command_creates_only_an_override_and_preserves_the_primary_key() {
    let f = Fixture::new();
    f.set_key("PRIMARY_DUMMY_KEY");
    let original = fs::read(f.path(".env")).unwrap();
    let result = f.input(
        &[
            "ig",
            "config",
            "set-key",
            "--operation",
            "edit",
            "--stdin",
            "--json",
        ],
        b"SECONDARY_DUMMY_KEY\n",
    );
    success(&result);
    assert!(!result.stdout.contains("SECONDARY_DUMMY_KEY"));
    assert_eq!(fs::read(f.path(".env")).unwrap(), original);
    let secondary = fs::read_to_string(f.path("edit/.env")).unwrap();
    assert!(!secondary.contains("BMCLI_DATA_DIR"));
    success(&f.run(&["ig", "config", "show", "--operation", "edit", "--json"]));
    invalid(&f.run(&[
        "ig",
        "config",
        "show",
        "--operation",
        "edit",
        "--env-file",
        "other.env",
        "--json",
    ]));
}

#[test]
fn database_management_requires_explicit_clear_and_never_removes_env_or_media() {
    let f = Fixture::new();
    let original = fs::read(f.path(".env")).unwrap();
    f.write("data/outputs/keep.txt", "user media remains");
    let before = f.run(&["db", "status", "--json"]);
    success(&before);
    assert_eq!(before.value()["exists"], false);
    success(&f.run(&["db", "migrate", "--json"]));
    success(&f.run(&["db", "check", "--json"]));
    let refused = f.run(&["db", "clear", "--json"]);
    assert_ne!(refused.code, 0);
    let backup = f.run(&["db", "backup", "--json"]);
    success(&backup);
    assert!(Path::new(backup.value()["backup"].as_str().unwrap()).is_file());
    success(&f.run(&["db", "clear", "--force", "--json"]));
    success(&f.run(&[
        "db",
        "restore",
        "--from",
        backup.value()["backup"].as_str().unwrap(),
        "--json",
    ]));
    assert_eq!(fs::read(f.path(".env")).unwrap(), original);
    assert_eq!(
        fs::read_to_string(f.path("data/outputs/keep.txt")).unwrap(),
        "user media remains"
    );
}

#[test]
fn both_native_binaries_show_root_help_feature_registration_and_version() {
    let f = Fixture::new();
    for binary in [SHORT, LONG] {
        for args in [vec!["--help"], vec![]] {
            let result = f.run_binary(binary, &args);
            success(&result);
            for expected in ["BoringMokeCli", "image-generator", "ig"] {
                assert!(result.stdout.contains(expected), "{}", result.stdout);
            }
        }
        let version = f.run_binary(binary, &["--version"]);
        success(&version);
        assert!(version.stdout.contains(env!("CARGO_PKG_VERSION")));
    }
}

#[test]
fn feature_and_operation_help_work_without_loading_credentials() {
    let f = Fixture::new();
    for feature in ["ig", "image-generator"] {
        for suffix in [vec![], vec!["--help"]] {
            let mut args = vec![feature];
            args.extend(suffix);
            let result = f.run(&args);
            success(&result);
            for operation in [
                "generate",
                "edit",
                "batch",
                "video",
                "video-batch",
                "config",
                "doctor",
                "jobs",
                "resume",
            ] {
                assert!(result.stdout.contains(operation), "{}", result.stdout);
            }
        }
        let result = f.run(&[feature, "generate", "--help"]);
        success(&result);
        assert!(result.stdout.contains("--prompt"));
    }
}

#[test]
fn feature_aliases_and_binary_aliases_produce_the_same_dry_run_manifest() {
    let f = Fixture::new();
    let mut expected = None;
    for binary in [SHORT, LONG] {
        for feature in ["ig", "image-generator"] {
            let result = f.run_binary(
                binary,
                &[
                    feature,
                    "generate",
                    "--prompt",
                    "月光下的猫",
                    "--request-id",
                    "alias-shared",
                    "--dry-run",
                    "--json",
                ],
            );
            success(&result);
            let value = result.value();
            assert_eq!(value["status"], "dry-run");
            assert_eq!(value["manifest"]["feature"], "image-generator");
            let mut manifest = value["manifest"].clone();
            manifest.as_object_mut().unwrap().remove("created_at_unix");
            if let Some(previous) = &expected {
                assert_eq!(&manifest, previous);
            } else {
                expected = Some(manifest);
            }
        }
    }
    assert!(
        !f.path("data").exists(),
        "dry-run must not save a request or create data directories"
    );
}

#[test]
fn old_top_level_commands_and_unknown_alias_operations_are_structured_argument_failures() {
    let f = Fixture::new();
    for args in [
        vec!["image", "generate", "--json"],
        vec!["video", "generate", "--json"],
        vec!["config", "legacy-setting", "--json"],
        vec!["ig", "unknown-operation", "--json"],
    ] {
        invalid(&f.run(&args));
    }
    assert!(!f.path("data").exists());
}

#[test]
fn image_generate_dry_run_is_offline_and_accepts_explicit_output_and_storage_paths() {
    let f = Fixture::new();
    let result = f.run(&[
        "ig",
        "generate",
        "--prompt",
        "猫",
        "--n",
        "2",
        "--size",
        "1024x1024",
        "--quality",
        "low",
        "--format",
        "webp",
        "--request-id",
        "image",
        "--data-dir",
        "portable-data",
        "--output-dir",
        "renders",
        "--dry-run",
        "--json",
    ]);
    success(&result);
    let value = result.value();
    assert_eq!(value["manifest"]["kind"], "image");
    assert_eq!(value["manifest"]["jobs"][0]["n"], 2);
    assert_eq!(value["manifest"]["jobs"][0]["format"], "webp");
    assert_eq!(
        Path::new(value["manifest"]["output_dir"].as_str().unwrap()),
        f.path("renders")
    );
    assert!(!f.path("portable-data").exists());
}

#[test]
fn image_edit_dry_run_checks_relative_repeated_images_and_mask_before_credentials() {
    let f = Fixture::new();
    f.image("photo.png");
    f.image("mask.png");
    let result = f.run(&[
        "image-generator",
        "edit",
        "--prompt",
        "改成蓝色",
        "--image",
        "photo.png",
        "--image",
        "./photo.png",
        "--mask",
        "mask.png",
        "--dry-run",
        "--json",
    ]);
    success(&result);
    let value = result.value();
    let job = &value["manifest"]["jobs"][0];
    assert_eq!(value["manifest"]["kind"], "edit");
    assert_eq!(job["images"].as_array().unwrap().len(), 2);
    for reference in job["images"].as_array().unwrap() {
        assert_eq!(
            fs::canonicalize(reference.as_str().unwrap()).unwrap(),
            fs::canonicalize(f.path("photo.png")).unwrap()
        );
    }
    assert!(value["manifest"]["sources"].as_object().unwrap().len() >= 2);
}

#[test]
fn image_batch_accepts_bom_array_and_preserves_job_order() {
    let f = Fixture::new();
    f.write(
        "jobs.json",
        "\u{feff}[{\"prompt\":\"第一张\"},{\"prompt\":\"第二张\",\"n\":2}]",
    );
    let result = f.run(&[
        "ig",
        "batch",
        "--file",
        "jobs.json",
        "--concurrency",
        "2",
        "--dry-run",
        "--json",
    ]);
    success(&result);
    let value = result.value();
    assert_eq!(value["manifest"]["batch"], true);
    assert_eq!(value["manifest"]["concurrency"], 2);
    assert_eq!(value["manifest"]["jobs"][0]["prompt"], "第一张");
    assert_eq!(value["manifest"]["jobs"][1]["prompt"], "第二张");
}

#[test]
fn video_dry_run_requires_model_and_resolves_relative_reference() {
    let f = Fixture::new();
    f.image("reference.png");
    let result = f.run(&[
        "ig",
        "video",
        "--prompt",
        "move",
        "--model",
        "veo_3_1",
        "--seconds",
        "8",
        "--size",
        "1280x720",
        "--reference",
        "reference.png",
        "--dry-run",
        "--json",
    ]);
    success(&result);
    let value = result.value();
    let job = &value["manifest"]["jobs"][0];
    assert_eq!(value["manifest"]["kind"], "video");
    assert_eq!(job["seconds"], "8");
    assert_eq!(
        Path::new(job["input_reference"].as_str().unwrap()),
        f.path("reference.png")
    );
}

#[test]
fn video_batch_accepts_bom_object_and_resolves_material_relative_to_the_json_file() {
    let f = Fixture::new();
    f.image("inputs/reference.png");
    f.write(
        "inputs/jobs.json",
        format!(
            "\u{feff}{}",
            json!({"jobs":[{"prompt":"move","model":"veo_3_1","input_reference":"reference.png"}]})
        ),
    );
    let result = f.run(&[
        "image-generator",
        "video-batch",
        "--file",
        "inputs/jobs.json",
        "--dry-run",
        "--json",
    ]);
    success(&result);
    let value = result.value();
    assert_eq!(value["manifest"]["kind"], "video");
    assert_eq!(value["manifest"]["batch"], true);
    assert_eq!(
        Path::new(
            value["manifest"]["jobs"][0]["input_reference"]
                .as_str()
                .unwrap()
        ),
        f.path("inputs/reference.png")
    );
}

#[test]
fn prompt_file_supports_utf8_bom_unicode_and_newlines() {
    let f = Fixture::new();
    f.write("prompt.txt", "\u{feff}月光下的猫\n第二行");
    let result = f.run(&[
        "ig",
        "generate",
        "--prompt-file",
        "prompt.txt",
        "--dry-run",
        "--json",
    ]);
    success(&result);
    assert_eq!(
        result.value()["manifest"]["jobs"][0]["prompt"],
        "月光下的猫\n第二行"
    );
}

#[test]
fn strict_unknown_duplicate_inapplicable_and_invalid_numeric_parameters_fail_before_key_loading() {
    let f = Fixture::new();
    for suffix in [
        vec!["--unknown", "x"],
        vec!["--prompt", "again"],
        vec!["--seconds", "8"],
        vec!["--n", "0"],
        vec!["--n", "1.5"],
        vec!["--timeout", "NaN"],
        vec!["--poll-interval", "0"],
        vec!["--size", "999x999"],
        vec!["--request-id", "../escape"],
    ] {
        let mut args = vec!["ig", "generate", "--prompt", "cat", "--json"];
        args.extend(suffix);
        invalid(&f.run(&args));
    }
    assert!(!f.path("data").exists());
}

#[test]
fn required_prompts_models_and_mutually_exclusive_prompt_arguments_are_checked() {
    let f = Fixture::new();
    f.write("prompt.txt", "cat");
    for args in [
        vec!["ig", "generate", "--json"],
        vec!["ig", "generate", "--prompt", "", "--json"],
        vec![
            "ig",
            "generate",
            "--prompt",
            "cat",
            "--prompt-file",
            "prompt.txt",
            "--json",
        ],
        vec!["ig", "video", "--prompt", "move", "--json"],
    ] {
        invalid(&f.run(&args));
    }
}

#[test]
fn invalid_reference_urls_and_missing_or_wrong_type_local_files_are_checked_offline() {
    let f = Fixture::new();
    f.write("wrong.png", "not an image");
    for reference in [
        "https://",
        "https://name:secret@cdn.example.test/input.png",
        "http://cdn.example.test/input.png",
        "missing.png",
        "wrong.png",
    ] {
        invalid(&f.run(&[
            "ig",
            "video",
            "--prompt",
            "move",
            "--model",
            "veo_3_1",
            "--reference",
            reference,
            "--dry-run",
            "--json",
        ]));
    }
    assert!(!f.path("data").exists());
}

#[test]
fn every_batch_job_is_validated_before_credentials_or_any_request_record() {
    let f = Fixture::new();
    for (name, body) in [
        (
            "invalid.json",
            json!([{"prompt":"valid"},{"prompt":"invalid","size":"999x999"}]),
        ),
        (
            "unknown.json",
            json!({"jobs":[{"prompt":"cat","typo":true}]}),
        ),
        ("empty.json", json!([])),
    ] {
        f.write(name, body.to_string());
        invalid(&f.run(&["ig", "batch", "--file", name, "--json"]));
    }
    assert!(!f.path("data").exists());
}

#[test]
fn ordinary_generation_without_a_key_fails_actionably_and_never_creates_a_request() {
    let f = Fixture::new();
    let result = f.run(&["ig", "generate", "--prompt", "cat", "--json"]);
    assert_eq!(result.code, 1);
    let value = result.value();
    assert_eq!(value["error"]["code"], "RUNTIME_ERROR");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("BMCLI_API_KEY")
    );
    assert!(!f.path("data").exists());
}

#[test]
fn default_user_config_is_shared_between_working_directories_and_ignores_cwd_dotenv() {
    let f = Fixture::new();
    f.set_key("SHARED_DUMMY_KEY");
    fs::create_dir_all(f.path("another-project")).unwrap();
    f.write(
        "another-project/.env",
        "BMCLI_BASE_URL=not-a-url\nBMCLI_API_KEY=CWD_KEY_MUST_NOT_LOAD\n",
    );
    let result = response(
        f.command(SHORT, &["ig", "config", "show", "--json"])
            .current_dir(f.path("another-project"))
            .output()
            .unwrap(),
    );
    success(&result);
    assert_eq!(result.value()["key_configured"], true);
    assert_eq!(result.value()["base_url"], "https://api.example.test");
    assert_eq!(
        Path::new(result.value()["env_file"].as_str().unwrap()),
        f.path(".env")
    );
    assert!(!result.stdout.contains("SHARED_DUMMY_KEY"));
    assert!(!result.stdout.contains("CWD_KEY_MUST_NOT_LOAD"));
}

#[test]
fn set_key_stdin_creates_default_user_file_and_never_echoes_the_secret() {
    let f = Fixture::new();
    fs::remove_file(f.path(".env")).unwrap();
    let secret = "DUMMY-$#'\\\"-key";
    let result = f.input(
        &["ig", "config", "set-key", "--stdin", "--json"],
        format!("{secret}\r\n").as_bytes(),
    );
    success(&result);
    assert_eq!(result.value()["status"], "configured");
    assert_eq!(result.value()["key_configured"], true);
    assert_eq!(
        Path::new(result.value()["env_file"].as_str().unwrap()),
        f.path(".env")
    );
    assert!(!result.stdout.contains(secret));
    assert!(!result.stderr.contains(secret));
    let settings = boring_moke_cli::config::inspect(&f.path(""), Some(Path::new(".env"))).unwrap();
    assert_eq!(settings.api_key().unwrap(), secret);
    assert_eq!(settings.base_url, "https://api.ccimz.com");
    assert_eq!(settings.image_model, "auto");
    assert!(!f.path("data").exists());
}

#[test]
fn set_key_stdin_updates_only_explicit_selected_file_and_preserves_other_settings() {
    let f = Fixture::new();
    let before = fs::read(f.path(".env")).unwrap();
    f.write("profiles/custom.env", "# keep this comment\nBMCLI_BASE_URL=https://selected.example.test\nBMCLI_API_KEY=old\nBMCLI_IMAGE_MODEL=custom-model\nBMCLI_DATA_DIR=custom-data\n");
    let result = f.input(
        &[
            "ig",
            "config",
            "set-key",
            "--stdin",
            "--env-file",
            "profiles/custom.env",
            "--json",
        ],
        b"NEW_DUMMY_KEY\n",
    );
    success(&result);
    assert!(!result.stdout.contains("NEW_DUMMY_KEY"));
    assert_eq!(fs::read(f.path(".env")).unwrap(), before);
    let settings =
        boring_moke_cli::config::inspect(&f.path(""), Some(Path::new("profiles/custom.env")))
            .unwrap();
    assert_eq!(settings.api_key().unwrap(), "NEW_DUMMY_KEY");
    assert_eq!(settings.base_url, "https://selected.example.test");
    assert_eq!(settings.image_model, "custom-model");
    assert!(
        fs::read_to_string(f.path("profiles/custom.env"))
            .unwrap()
            .contains("# keep this comment")
    );
}

#[test]
fn set_key_rejects_empty_multiline_and_oversized_stdin_without_changing_the_file() {
    let f = Fixture::new();
    let before = fs::read(f.path(".env")).unwrap();
    for input in [
        vec![],
        b"\n".to_vec(),
        b"DUMMY_ONE\nDUMMY_TWO\n".to_vec(),
        vec![b'x'; 5000],
    ] {
        let result = f.input(&["ig", "config", "set-key", "--stdin", "--json"], &input);
        assert_eq!(result.code, 1);
        assert_eq!(result.value()["status"], "failed");
        assert_eq!(fs::read(f.path(".env")).unwrap(), before);
        assert!(!result.stdout.contains("DUMMY_ONE"));
        assert!(!result.stderr.contains("DUMMY_ONE"));
    }
}

#[test]
fn set_key_requires_explicit_stdin_mode_without_a_terminal() {
    let f = Fixture::new();
    let result = response(
        f.command(SHORT, &["ig", "config", "set-key", "--json"])
            .stdin(Stdio::null())
            .output()
            .unwrap(),
    );
    invalid(&result);
    assert!(
        result.value()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--stdin")
    );
}

#[test]
fn configuration_inspection_and_offline_doctor_never_print_dotenv_api_keys() {
    let f = Fixture::new();
    f.set_key("OFFLINE_DUMMY_SECRET");
    for operation in [
        vec!["ig", "config", "show", "--json"],
        vec!["image-generator", "doctor", "--json"],
    ] {
        let result = response(f.command(SHORT, &operation).output().unwrap());
        success(&result);
        assert_eq!(result.value()["key_source"], "dotenv");
        assert_eq!(
            Path::new(result.value()["env_file"].as_str().unwrap()),
            f.path(".env")
        );
        assert!(!result.stdout.contains("OFFLINE_DUMMY_SECRET"));
        assert!(!result.stderr.contains("OFFLINE_DUMMY_SECRET"));
    }
    f.set_key("");
    let missing = f.run(&["ig", "doctor", "--json"]);
    assert_eq!(missing.code, 1);
    assert_eq!(missing.value()["status"], "needs-configuration");
    assert!(!f.path("data").exists());
}

#[test]
fn process_environment_cannot_override_the_selected_dotenv_configuration() {
    let f = Fixture::new();
    let result = response(
        f.command(SHORT, &["ig", "config", "show", "--json"])
            .env("BMCLI_API_KEY", "PROCESS_SECRET_MUST_BE_IGNORED")
            .env("BMCLI_BASE_URL", "https://process.example.test")
            .env("BMCLI_IMAGE_MODEL", "process-model")
            .env("BMCLI_DATA_DIR", "process-data")
            .output()
            .unwrap(),
    );
    success(&result);
    let value = result.value();
    assert_eq!(value["base_url"], "https://api.example.test");
    assert_eq!(value["image_model"], "gpt-image-2");
    assert_eq!(value["key_source"], "missing");
    assert_eq!(value["key_configured"], false);
    assert_eq!(
        Path::new(value["data_dir"].as_str().unwrap()),
        f.path("data")
    );
    assert!(!result.stdout.contains("PROCESS_SECRET_MUST_BE_IGNORED"));
}

#[test]
fn missing_default_dotenv_does_not_fall_back_to_process_environment() {
    let f = Fixture::new();
    fs::remove_file(f.path(".env")).unwrap();
    let result = response(
        f.command(SHORT, &["ig", "config", "show", "--json"])
            .env("BMCLI_API_KEY", "PROCESS_SECRET_MUST_BE_IGNORED")
            .env("BMCLI_BASE_URL", "https://process.example.test")
            .output()
            .unwrap(),
    );
    success(&result);
    assert_eq!(result.value()["key_source"], "missing");
    assert_eq!(result.value()["key_configured"], false);
    assert_ne!(result.value()["base_url"], "https://process.example.test");
    assert_eq!(
        Path::new(result.value()["env_file"].as_str().unwrap()),
        f.path(".env")
    );
}

#[test]
fn explicit_env_file_is_selected_from_another_cwd_and_data_is_relative_to_that_file() {
    let f = Fixture::new();
    f.write("profile/selected.env", "BMCLI_BASE_URL=https://selected.example.test\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=gpt-image-2\nBMCLI_DATA_DIR=selected-data\n");
    fs::create_dir_all(f.path("unrelated-cwd")).unwrap();
    let selected = f.path("profile/selected.env");
    let result = response(
        f.command(
            SHORT,
            &[
                "--env-file",
                selected.to_str().unwrap(),
                "ig",
                "config",
                "show",
                "--json",
            ],
        )
        .current_dir(f.path("unrelated-cwd"))
        .output()
        .unwrap(),
    );
    success(&result);
    let value = result.value();
    assert_eq!(value["base_url"], "https://selected.example.test");
    assert_eq!(Path::new(value["env_file"].as_str().unwrap()), selected);
    assert_eq!(
        Path::new(value["data_dir"].as_str().unwrap()),
        f.path("profile/selected-data")
    );
    assert!(!f.path("profile/selected-data").exists());
}

#[test]
fn empty_jobs_list_is_offline_and_bad_job_ids_are_argument_errors() {
    let f = Fixture::new();
    let result = f.run(&["ig", "jobs", "list", "--json"]);
    success(&result);
    assert_eq!(result.value()["jobs"], json!([]));
    for args in [
        vec!["ig", "jobs", "show", "../escape", "--json"],
        vec!["ig", "resume", "../escape", "--json"],
        vec!["ig", "resume", "missing", "--json"],
    ] {
        invalid(&f.run(&args));
    }
    assert!(!f.path("data").exists());
}

#[test]
fn all_real_process_error_stdout_is_a_single_json_object() {
    let f = Fixture::new();
    for binary in [SHORT, LONG] {
        let result = f.run_binary(binary, &["ig", "generate", "--bogus", "--json"]);
        invalid(&result);
        assert_eq!(result.stdout.lines().count(), 1);
        assert!(result.stderr.is_empty());
    }
}

fn persisted_edit(f: &Fixture, id: &str) -> Value {
    f.image("source.png");
    let result = f.run(&[
        "ig",
        "edit",
        "--prompt",
        "blue",
        "--image",
        "source.png",
        "--request-id",
        id,
        "--dry-run",
        "--json",
    ]);
    success(&result);
    let manifest = result.value()["manifest"].clone();
    f.write(&format!("data/requests/{id}.json"), manifest.to_string());
    manifest
}

fn save_failed_image_request(f: &Fixture, manifest: &Value, key: &str) {
    assert_eq!(manifest["kind"], "image");
    assert_eq!(manifest["batch"], false);
    let id = manifest["request_id"].as_str().unwrap();
    f.write(&format!("data/requests/{id}.json"), manifest.to_string());
    let fingerprint = json!({
        "kind":"image", "input":manifest["jobs"][0], "image_model":manifest["image_model"],
        "endpoint":manifest["base_url"],
        "credential":hex::encode(Sha256::digest(key.as_bytes()))
    });
    f.write(
        &format!("data/jobs/{id}.json"),
        json!({
            "state":"failed", "error":"OFFLINE_CACHED_FAILURE",
            "fingerprint":hex::encode(Sha256::digest(serde_json::to_vec(&fingerprint).unwrap()))
        })
        .to_string(),
    );
}

fn cached_failure(result: &Response) {
    assert_eq!(result.code, 1, "{}\n{}", result.stdout, result.stderr);
    assert_eq!(result.value()["error"]["message"], "OFFLINE_CACHED_FAILURE");
}

fn printed_resume(result: &Response) -> &str {
    result
        .stderr
        .lines()
        .find_map(|line| line.split_once("Resume: ").map(|(_, command)| command))
        .expect("a real saved request must print its resume command")
}

#[test]
fn implicit_resume_hint_keeps_secondary_endpoint_and_key_inheritance() {
    let f = Fixture::new();
    f.set_key("PRIMARY_DUMMY_KEY");
    let secondary_key = "SECONDARY_DUMMY_KEY";
    f.write("generate/.env", format!("BMCLI_BASE_URL=https://secondary.example.test\nBMCLI_API_KEY={secondary_key}\nBMCLI_IMAGE_MODEL=gpt-image-2\n"));
    let preview = f.run(&[
        "ig",
        "generate",
        "--prompt",
        "cat",
        "--request-id",
        "scoped-hint",
        "--dry-run",
        "--json",
    ]);
    success(&preview);
    let manifest = preview.value()["manifest"].clone();
    assert_eq!(manifest["base_url"], "https://secondary.example.test");
    save_failed_image_request(&f, &manifest, secondary_key);

    let started = f.run(&[
        "ig",
        "generate",
        "--prompt",
        "cat",
        "--request-id",
        "scoped-hint",
        "--timeout",
        "1",
        "--json",
    ]);
    cached_failure(&started);
    let data_argument = printed_resume(&started)
        .strip_prefix("bmcli ig resume scoped-hint --data-dir \"")
        .unwrap()
        .strip_suffix('"')
        .unwrap();
    assert_eq!(Path::new(data_argument), f.path("data"));
    assert!(!printed_resume(&started).contains("--env-file"));

    // Run the arguments printed above directly, without a shell. Reaching the
    // cached error proves the secondary endpoint and credential were preserved.
    let resumed = f.run(&[
        "ig",
        "resume",
        "scoped-hint",
        "--data-dir",
        data_argument,
        "--timeout",
        "1",
        "--json",
    ]);
    cached_failure(&resumed);
    assert_eq!(printed_resume(&resumed), printed_resume(&started));
    for result in [&started, &resumed] {
        for key in ["PRIMARY_DUMMY_KEY", secondary_key] {
            assert!(!result.stdout.contains(key));
            assert!(!result.stderr.contains(key));
        }
    }
}

#[test]
fn explicit_resume_hint_preserves_the_selected_absolute_env_path() {
    let f = Fixture::new();
    f.set_key("PRIMARY_DUMMY_KEY");
    f.write(
        "generate/.env",
        "BMCLI_BASE_URL=https://ignored.example.test\nBMCLI_API_KEY=IGNORED_DUMMY_KEY\n",
    );
    let key = "SELECTED_DUMMY_KEY";
    f.write("selected.env", format!("BMCLI_BASE_URL=https://selected.example.test\nBMCLI_API_KEY={key}\nBMCLI_IMAGE_MODEL=gpt-image-2\nBMCLI_DATA_DIR=data\n"));
    let preview = f.run(&[
        "ig",
        "generate",
        "--prompt",
        "cat",
        "--request-id",
        "explicit-hint",
        "--env-file",
        "selected.env",
        "--dry-run",
        "--json",
    ]);
    success(&preview);
    let manifest = preview.value()["manifest"].clone();
    assert_eq!(manifest["base_url"], "https://selected.example.test");
    save_failed_image_request(&f, &manifest, key);

    let started = f.run(&[
        "ig",
        "generate",
        "--prompt",
        "cat",
        "--request-id",
        "explicit-hint",
        "--env-file",
        "selected.env",
        "--timeout",
        "1",
        "--json",
    ]);
    cached_failure(&started);
    let arguments = printed_resume(&started)
        .strip_prefix("bmcli ig resume explicit-hint --data-dir \"")
        .unwrap();
    let (data_argument, selected_argument) = arguments.split_once("\" --env-file \"").unwrap();
    let selected_argument = selected_argument.strip_suffix('"').unwrap();
    assert_eq!(Path::new(data_argument), f.path("data"));
    assert_eq!(Path::new(selected_argument), f.path("selected.env"));
    assert!(Path::new(selected_argument).is_absolute());
    let resumed = f.run(&[
        "ig",
        "resume",
        "explicit-hint",
        "--data-dir",
        data_argument,
        "--env-file",
        selected_argument,
        "--timeout",
        "1",
        "--json",
    ]);
    cached_failure(&resumed);
    assert_eq!(printed_resume(&resumed), printed_resume(&started));
    for result in [&started, &resumed] {
        assert!(!result.stdout.contains(key));
        assert!(!result.stderr.contains(key));
    }
}

#[test]
fn a_saved_unsubmitted_manifest_resumes_dry_run_without_credentials_or_new_records() {
    let f = Fixture::new();
    let manifest = persisted_edit(&f, "saved");
    let result = f.run(&["ig", "resume", "saved", "--dry-run", "--json"]);
    success(&result);
    assert_eq!(result.value()["manifest"], manifest);
    assert!(!f.path("data/jobs").exists());
    let stored = fs::read_to_string(f.path("data/requests/saved.json")).unwrap();
    assert!(!stored.contains("api_key"));
    assert!(!stored.contains("apiKey"));
}

#[test]
fn automatic_image_selection_dry_runs_stay_offline_and_unsaved() {
    let f = Fixture::new();
    f.write(".env", "BMCLI_BASE_URL=https://api.example.test\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=auto\nBMCLI_DATA_DIR=data\n");
    f.image("source.png");
    f.write("jobs.json", r#"[{"prompt":"cat"},{"prompt":"dog"}]"#);
    for args in [
        vec!["ig", "generate", "--prompt", "cat", "--dry-run", "--json"],
        vec![
            "ig",
            "edit",
            "--prompt",
            "blue",
            "--image",
            "source.png",
            "--dry-run",
            "--json",
        ],
        vec!["ig", "batch", "--file", "jobs.json", "--dry-run", "--json"],
        vec![
            "ig",
            "video",
            "--prompt",
            "move",
            "--model",
            "veo",
            "--dry-run",
            "--json",
        ],
    ] {
        let result = f.run(&args);
        success(&result);
        assert_eq!(result.value()["manifest"]["image_model"], "auto");
        assert!(!f.path("data").exists());
    }
}

#[test]
fn automatic_resume_uses_the_saved_concrete_model_without_credentials_or_discovery() {
    let f = Fixture::new();
    let manifest = persisted_edit(&f, "pinned");
    f.write(".env", "BMCLI_BASE_URL=https://api.example.test\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=auto\nBMCLI_DATA_DIR=data\n");
    let resumed = f.run(&["ig", "resume", "pinned", "--dry-run", "--json"]);
    success(&resumed);
    assert_eq!(resumed.value()["manifest"], manifest);
    assert_eq!(resumed.value()["manifest"]["image_model"], "gpt-image-2");
    assert!(!f.path("data/jobs").exists());

    let mut changed = manifest.clone();
    changed["base_url"] = "https://different.example.test".into();
    f.write("data/requests/pinned.json", changed.to_string());
    invalid(&f.run(&["ig", "resume", "pinned", "--dry-run", "--json"]));

    changed = manifest;
    changed["image_model"] = "auto".into();
    f.write("data/requests/pinned.json", changed.to_string());
    let real = f.run(&["ig", "resume", "pinned", "--json"]);
    invalid(&real);
    assert!(
        real.value()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unresolved")
    );
    assert!(!f.path("data/jobs").exists());
}

#[test]
fn repeating_an_explicit_id_under_auto_uses_the_original_manifest_and_job_without_http() {
    let f = Fixture::new();
    let key = "DUMMY_AUTOMODEL_KEY";
    f.set_key(key);
    let preview = f.run(&[
        "ig",
        "generate",
        "--prompt",
        "cat",
        "--request-id",
        "same-auto-id",
        "--dry-run",
        "--json",
    ]);
    success(&preview);
    let manifest = preview.value()["manifest"].clone();
    f.write("data/requests/same-auto-id.json", manifest.to_string());
    let fingerprint = json!({
        "kind":"image", "input":manifest["jobs"][0], "image_model":"gpt-image-2",
        "endpoint":"https://api.example.test",
        "credential":hex::encode(Sha256::digest(key.as_bytes()))
    });
    f.write(
        "data/jobs/same-auto-id.json",
        json!({
            "state":"failed", "error":"OFFLINE_EXISTING_REQUEST",
            "fingerprint":hex::encode(Sha256::digest(serde_json::to_vec(&fingerprint).unwrap()))
        })
        .to_string(),
    );
    f.write(".env", format!("BMCLI_BASE_URL=https://api.example.test\nBMCLI_API_KEY={key}\nBMCLI_IMAGE_MODEL=auto\nBMCLI_DATA_DIR=data\n"));
    let repeated = f.run(&[
        "ig",
        "generate",
        "--prompt",
        "cat",
        "--request-id",
        "same-auto-id",
        "--timeout",
        "1",
        "--json",
    ]);
    assert_eq!(repeated.code, 1);
    assert_eq!(
        repeated.value()["error"]["message"],
        "OFFLINE_EXISTING_REQUEST"
    );
    assert_eq!(
        serde_json::from_str::<Value>(
            &fs::read_to_string(f.path("data/requests/same-auto-id.json")).unwrap()
        )
        .unwrap(),
        manifest
    );
    assert!(!repeated.stdout.contains(key));
    assert!(!repeated.stderr.contains(key));
}

#[test]
fn automatic_default_does_not_change_saved_video_model_or_require_discovery() {
    let f = Fixture::new();
    let preview = f.run(&[
        "ig",
        "video",
        "--prompt",
        "move",
        "--model",
        "veo",
        "--request-id",
        "old-video",
        "--dry-run",
        "--json",
    ]);
    success(&preview);
    let manifest = preview.value()["manifest"].clone();
    f.write("data/requests/old-video.json", manifest.to_string());
    f.write(".env", "BMCLI_BASE_URL=https://api.example.test\nBMCLI_API_KEY=\nBMCLI_IMAGE_MODEL=auto\nBMCLI_DATA_DIR=data\n");
    let resumed = f.run(&["ig", "resume", "old-video", "--dry-run", "--json"]);
    success(&resumed);
    assert_eq!(resumed.value()["manifest"], manifest);
    assert_eq!(resumed.value()["manifest"]["jobs"][0]["model"], "veo");
    assert!(!f.path("data/jobs").exists());
}

#[test]
fn an_unsubmitted_request_with_missing_original_material_cannot_resume() {
    let f = Fixture::new();
    persisted_edit(&f, "unsubmitted");
    fs::remove_file(f.path("source.png")).unwrap();
    invalid(&f.run(&["ig", "resume", "unsubmitted", "--dry-run", "--json"]));
    assert!(!f.path("data/jobs").exists());
}

#[test]
fn a_received_request_can_resume_dry_run_after_the_original_material_was_removed() {
    let f = Fixture::new();
    let manifest = persisted_edit(&f, "received");
    f.write(
        "data/jobs/received.json",
        json!({"state":"received"}).to_string(),
    );
    fs::remove_file(f.path("source.png")).unwrap();
    let result = f.run(&[
        "image-generator",
        "resume",
        "received",
        "--dry-run",
        "--json",
    ]);
    success(&result);
    assert_eq!(result.value()["manifest"], manifest);
}

#[test]
fn a_received_request_rejects_changed_material_still_present_at_the_original_path() {
    let f = Fixture::new();
    persisted_edit(&f, "changed");
    f.write(
        "data/jobs/changed.json",
        json!({"state":"received"}).to_string(),
    );
    let mut changed = STANDARD.decode(PNG).unwrap();
    *changed.last_mut().unwrap() ^= 1;
    f.write("source.png", changed);
    invalid(&f.run(&["ig", "resume", "changed", "--dry-run", "--json"]));
}

#[test]
fn jobs_show_and_list_report_persisted_states_without_loading_credentials() {
    let f = Fixture::new();
    let manifest = persisted_edit(&f, "inspect");
    f.write(
        "data/jobs/inspect.json",
        json!({"state":"received"}).to_string(),
    );
    let shown = f.run(&["ig", "jobs", "show", "inspect", "--json"]);
    success(&shown);
    assert_eq!(shown.value()["manifest"], manifest);
    assert_eq!(
        shown.value()["states"],
        json!([{"request_id":"inspect","state":"received"}])
    );
    let listed = f.run(&["ig", "jobs", "list", "--json"]);
    success(&listed);
    assert_eq!(listed.value()["jobs"][0]["request_id"], "inspect");
    assert_eq!(listed.value()["jobs"][0]["states"][0]["state"], "received");
    assert!(listed.value()["jobs"][0].get("manifest").is_none());
}

#[test]
fn resume_rejects_saved_endpoint_or_model_mismatches_before_loading_a_key() {
    let f = Fixture::new();
    let original = persisted_edit(&f, "endpoint");
    for (field, value) in [
        ("base_url", "https://another.example.test"),
        ("image_model", "another-model"),
    ] {
        let mut changed = original.clone();
        changed[field] = value.into();
        f.write("data/requests/endpoint.json", changed.to_string());
        invalid(&f.run(&["ig", "resume", "endpoint", "--dry-run", "--json"]));
    }
    assert!(!f.path("data/jobs").exists());
}

#[test]
fn persisted_request_identity_and_traversal_attempts_are_rejected() {
    let f = Fixture::new();
    let mut manifest = persisted_edit(&f, "identity");
    manifest["request_id"] = "another".into();
    f.write("data/requests/identity.json", manifest.to_string());
    invalid(&f.run(&["ig", "resume", "identity", "--dry-run", "--json"]));
    for id in ["../identity", "..\\identity", "a/b", "a\\b"] {
        invalid(&f.run(&["ig", "resume", id, "--dry-run", "--json"]));
    }
}
