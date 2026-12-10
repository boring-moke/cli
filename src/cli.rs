use crate::config::{self, Config, Settings};
use crate::media::{self, Service};
use anyhow::{Context, Result, bail};
use clap::{Args, CommandFactory, Parser, Subcommand};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Parser, Debug)]
#[command(
    name = "bmcli",
    version,
    about = "BoringMokeCli — native, extensible creative tools",
    long_about = "BoringMokeCli\nFull command: boring-moke-cli; short command: bmcli.\nUse image-generator (alias: ig) for image and video workflows."
)]
pub struct Cli {
    #[arg(long, global = true, help = "Write one result JSON object to stdout")]
    json: bool,
    #[arg(long, global = true, help = "Feature task data directory")]
    data_dir: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        help = "Select a local .env file (default: user config directory for image-generator)"
    )]
    env_file: Option<PathBuf>,
    #[command(subcommand)]
    feature: Option<Feature>,
}

#[derive(Subcommand, Debug)]
pub enum Feature {
    #[command(about = "Guide first-run env and data directory configuration")]
    Setup,
    #[command(
        subcommand,
        about = "Manage global env/data roots and public login settings"
    )]
    Config(RootConfigOp),
    #[command(subcommand, about = "Sign in to the shared cloud account using Logto")]
    Auth(AuthOp),
    #[command(
        subcommand,
        about = "Inspect, upgrade and recover the local SQLite database"
    )]
    Db(DbOp),
    #[command(
        name = "image-generator",
        visible_alias = "ig",
        about = "Generate/edit images and generate videos"
    )]
    ImageGenerator(ImageGenerator),
}

#[derive(Args, Debug)]
pub struct ImageGenerator {
    #[command(subcommand)]
    operation: Option<Operation>,
}

#[derive(Subcommand, Debug)]
enum Operation {
    #[command(about = "Serve five media tools over MCP stdio for AI applications")]
    Mcp,
    #[command(about = "Generate images from a prompt")]
    Generate(ImageArgs),
    #[command(about = "Edit reference images, with an optional PNG mask")]
    Edit(EditArgs),
    #[command(about = "Generate images from a JSON batch")]
    Batch(BatchArgs),
    #[command(about = "Generate a video using an explicit model")]
    Video(VideoArgs),
    #[command(about = "Generate videos from a JSON batch")]
    VideoBatch(BatchArgs),
    #[command(subcommand, about = "Configure credentials or show redacted settings")]
    Config(ConfigOp),
    #[command(about = "Inspect configuration; optionally query the models API")]
    Doctor {
        #[arg(long)]
        check_api: bool,
    },
    #[command(subcommand, about = "Inspect local requests without network access")]
    Jobs(JobsOp),
    #[command(about = "Resume a saved request without changing its parameters")]
    Resume(ResumeArgs),
}

#[derive(Subcommand, Debug)]
enum ConfigOp {
    #[command(about = "Guide global directory and feature configuration interactively")]
    Setup,
    Init {
        #[arg(long)]
        base_url: Option<String>,
        #[arg(long)]
        image_model: Option<String>,
    },
    #[command(about = "Save this feature's API Key to local .env using hidden input")]
    SetKey {
        #[arg(long, help = "Read a single Key from stdin instead of the terminal")]
        stdin: bool,
        #[arg(long, value_parser = crate::paths::OPERATIONS, conflicts_with = "env_file")]
        operation: Option<String>,
    },
    Show {
        #[arg(long, value_parser = crate::paths::OPERATIONS, conflicts_with = "env_file")]
        operation: Option<String>,
    },
}
#[derive(Subcommand, Debug)]
pub enum RootConfigOp {
    Init {
        #[arg(long)]
        env_root: PathBuf,
        #[arg(long)]
        data_root: PathBuf,
    },
    Show,
}
#[derive(Subcommand, Debug)]
pub enum AuthOp {
    Login {
        #[arg(long)]
        endpoint: Option<String>,
        #[arg(long)]
        client_id: Option<String>,
        #[arg(long = "resource", action = clap::ArgAction::Append)]
        resources: Vec<String>,
        #[arg(long = "scope", action = clap::ArgAction::Append)]
        scopes: Vec<String>,
        #[arg(long, default_value = "300", value_parser = positive_duration)]
        timeout: f64,
        #[arg(long)]
        no_browser: bool,
    },
    Status,
    Refresh {
        #[arg(long)]
        resource: Option<String>,
    },
    Logout {
        #[arg(long)]
        local_only: bool,
    },
}
#[derive(Subcommand, Debug)]
pub enum DbOp {
    Status,
    Check,
    Migrate,
    Backup {
        #[arg(long)]
        output: Option<PathBuf>,
    },
    Repair,
    Restore {
        #[arg(long = "from")]
        source: PathBuf,
    },
    Clear {
        #[arg(long)]
        force: bool,
    },
}
#[derive(Subcommand, Debug)]
enum JobsOp {
    List,
    Show { id: String },
}

#[derive(Args, Debug)]
#[group(required = true, multiple = false)]
struct Prompt {
    #[arg(long)]
    prompt: Option<String>,
    #[arg(long)]
    prompt_file: Option<PathBuf>,
}
#[derive(Args, Debug)]
struct WaitOptions {
    #[arg(long, default_value = "1800", value_parser = positive_duration)]
    timeout: f64,
    #[arg(long, default_value = "5", value_parser = poll_duration)]
    poll_interval: f64,
    #[arg(long)]
    dry_run: bool,
}
#[derive(Args, Debug)]
struct RunOptions {
    #[arg(long)]
    request_id: Option<String>,
    #[arg(long)]
    output_dir: Option<PathBuf>,
    #[command(flatten)]
    wait: WaitOptions,
}
#[derive(Args, Debug)]
struct ImageArgs {
    #[command(flatten)]
    prompt: Prompt,
    #[arg(long, default_value_t = 1)]
    n: u8,
    #[arg(long, default_value = "auto")]
    size: String,
    #[arg(long, default_value = "auto", value_parser = ["auto", "low", "medium", "high"])]
    quality: String,
    #[arg(long, default_value = "png", value_parser = ["png", "jpeg", "webp"])]
    format: String,
    #[command(flatten)]
    run: RunOptions,
}
#[derive(Args, Debug)]
struct EditArgs {
    #[command(flatten)]
    prompt: Prompt,
    #[arg(long, required = true, action = clap::ArgAction::Append)]
    image: Vec<String>,
    #[arg(long)]
    mask: Option<String>,
    #[arg(long, default_value_t = 1)]
    n: u8,
    #[arg(long, default_value = "auto")]
    size: String,
    #[arg(long, default_value = "auto", value_parser = ["auto", "low", "medium", "high"])]
    quality: String,
    #[command(flatten)]
    run: RunOptions,
}
#[derive(Args, Debug)]
struct VideoArgs {
    #[command(flatten)]
    prompt: Prompt,
    #[arg(long)]
    model: String,
    #[arg(long)]
    seconds: Option<String>,
    #[arg(long)]
    size: Option<String>,
    #[arg(long)]
    reference: Option<String>,
    #[command(flatten)]
    run: RunOptions,
}
#[derive(Args, Debug)]
struct BatchArgs {
    #[arg(long)]
    file: PathBuf,
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(1..=3))]
    concurrency: u8,
    #[command(flatten)]
    run: RunOptions,
}
#[derive(Args, Debug)]
struct ResumeArgs {
    id: String,
    #[command(flatten)]
    wait: WaitOptions,
}

fn positive_duration(value: &str) -> std::result::Result<f64, String> {
    let n: f64 = value.parse().map_err(|_| "must be numeric")?;
    if n.is_finite() && (0.01..=86400.).contains(&n) {
        Ok(n)
    } else {
        Err("must be between 0.01 and 86400 seconds".into())
    }
}
fn poll_duration(value: &str) -> std::result::Result<f64, String> {
    let n: f64 = value.parse().map_err(|_| "must be numeric")?;
    if n.is_finite() && (0.001..=60.).contains(&n) {
        Ok(n)
    } else {
        Err("must be between 0.001 and 60 seconds".into())
    }
}

#[derive(Debug)]
struct Failure {
    message: String,
    exit: i32,
    code: &'static str,
}
type AppResult<T> = std::result::Result<T, Failure>;
fn invalid(e: impl std::fmt::Display) -> Failure {
    Failure {
        message: e.to_string(),
        exit: 2,
        code: "INVALID_ARGUMENT",
    }
}
fn runtime(e: impl std::fmt::Display) -> Failure {
    Failure {
        message: e.to_string(),
        exit: 1,
        code: "RUNTIME_ERROR",
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    feature: String,
    request_id: String,
    created_at_unix: u64,
    kind: String,
    batch: bool,
    jobs: Vec<Value>,
    sources: BTreeMap<String, String>,
    base_url: String,
    image_model: String,
    output_dir: PathBuf,
    concurrency: usize,
    fingerprint: String,
}
fn validate_manifest(manifest: &Manifest, id: &str) -> Result<()> {
    if manifest.version != 2
        || manifest.feature != "image-generator"
        || manifest.request_id != id
        || !["image", "edit", "video"].contains(&manifest.kind.as_str())
        || manifest.jobs.is_empty()
        || manifest.jobs.len() > 20
        || (!manifest.batch && manifest.jobs.len() != 1)
        || !(1..=3).contains(&manifest.concurrency)
    {
        bail!("Unsupported or damaged request manifest");
    }
    Ok(())
}
fn concrete_image_model(value: &str) -> Result<String> {
    let model = config::model_name(value)?;
    if model != value {
        bail!("Saved image model must be an exact model identifier");
    }
    if model == crate::models::AUTO_IMAGE_MODEL {
        bail!(
            "Saved image model is unresolved; use a new request ID instead of changing an existing request"
        );
    }
    Ok(model)
}
fn request_image_model(
    configured: &str,
    kind: &str,
    dry_run: bool,
    saved: Option<&str>,
    discover: impl FnOnce() -> Result<String>,
) -> Result<String> {
    if kind == "video" || dry_run || configured != crate::models::AUTO_IMAGE_MODEL {
        return Ok(configured.to_owned());
    }
    if let Some(model) = saved {
        return concrete_image_model(model);
    }
    concrete_image_model(&discover()?)
}
fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn valid_id(id: &str, batch: bool) -> Result<()> {
    if id.is_empty()
        || id.len() > if batch { 90 } else { 100 }
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        bail!(
            "request-id must contain 1–{} ASCII letters, digits, underscores or hyphens",
            if batch { 90 } else { 100 }
        );
    }
    Ok(())
}
fn absolute(base: &Path, value: impl AsRef<Path>) -> PathBuf {
    let p = value.as_ref();
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}
fn reference(base: &Path, value: &str) -> Result<String> {
    if value.trim().is_empty() {
        bail!("Reference path cannot be empty");
    }
    if value.to_lowercase().starts_with("https://") {
        let url = url::Url::parse(value).context("Invalid HTTPS reference")?;
        let authority = value
            .split_once("://")
            .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""));
        if url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || authority.is_some_and(|a| a.contains('@'))
        {
            bail!("HTTPS references must not contain credentials");
        }
        return Ok(url.to_string());
    }
    if !Path::new(value).is_absolute() && value.contains("://") {
        bail!("Remote references must use HTTPS");
    }
    Ok(absolute(base, value).to_string_lossy().into_owned())
}
fn read_json(path: &Path, limit: u64) -> Result<Value> {
    if fs::metadata(path)
        .with_context(|| format!("Cannot read {}", path.display()))?
        .len()
        > limit
    {
        bail!("JSON file too large");
    }
    let text = fs::read_to_string(path).context("Cannot read UTF-8 JSON")?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).context("Invalid JSON")
}
fn prompt_text(prompt: &Prompt, cwd: &Path) -> Result<String> {
    if let Some(file) = &prompt.prompt_file {
        let path = absolute(cwd, file);
        if fs::metadata(&path)?.len() > 128000 {
            bail!("Prompt file must be at most 128KB");
        }
        Ok(fs::read_to_string(path)?
            .trim_start_matches('\u{feff}')
            .into())
    } else {
        prompt.prompt.clone().context("Missing prompt")
    }
}
fn normalize(kind: &str, value: Value, base: &Path, model: &str) -> Result<Value> {
    let allowed: &[&str] = match kind {
        "image" => &["prompt", "n", "size", "quality", "format"],
        "edit" => &["prompt", "images", "mask", "n", "size", "quality"],
        "video" => &["prompt", "model", "seconds", "size", "input_reference"],
        _ => bail!("Unknown media kind"),
    };
    let mut object = value
        .as_object()
        .context("Each job must be an object")?
        .clone();
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            bail!("Unsupported job field: {key}");
        }
    }
    if let Some(images) = object.get_mut("images").and_then(Value::as_array_mut) {
        for image in images {
            *image = Value::String(reference(
                base,
                image.as_str().context("Image path must be text")?,
            )?);
        }
    }
    for key in ["mask", "input_reference"] {
        if let Some(value) = object.get_mut(key) {
            *value = Value::String(reference(
                base,
                value.as_str().context("Reference must be text")?,
            )?);
        }
    }
    let value = Value::Object(object);
    media::validate(kind, &value, model)?;
    Ok(value)
}

fn check_local(jobs: &[Value], resumable: &[bool]) -> Result<BTreeMap<String, String>> {
    let mut hashes = BTreeMap::new();
    for (i, job) in jobs.iter().enumerate() {
        let mut files: Vec<&str> = job
            .get("images")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        for field in ["mask", "input_reference"] {
            if let Some(s) = job[field].as_str() {
                files.push(s);
            }
        }
        for file in files {
            if file.starts_with("https://") {
                continue;
            }
            if resumable.get(i).copied().unwrap_or(false) && !Path::new(file).exists() {
                continue;
            }
            let meta = fs::metadata(file).with_context(|| format!("Reference missing: {file}"))?;
            let limit = if job["mask"].as_str() == Some(file) {
                4
            } else {
                25
            } * 1024
                * 1024;
            if !meta.is_file() || meta.len() >= limit {
                bail!("Reference exceeds file size limit");
            }
            let bytes = fs::read(file)?;
            let png = bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n");
            let jpeg = bytes.starts_with(&[255, 216, 255]);
            let webp = bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP";
            if !png && !jpeg && !webp {
                bail!("Reference must be PNG, JPEG or WebP");
            }
            if job["mask"].as_str() == Some(file) && !png {
                bail!("Mask must be PNG");
            }
            hashes.insert(file.into(), sha(&bytes));
        }
        if let (Some(mask), Some(first)) = (job["mask"].as_str(), job["images"][0].as_str())
            && hashes.contains_key(mask)
            && hashes.contains_key(first)
        {
            let a = fs::read(first)?;
            let b = fs::read(mask)?;
            if a.starts_with(b"\x89PNG") && a[16..24] != b[16..24] {
                bail!("Mask and first image dimensions differ");
            }
        }
    }
    Ok(hashes)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    fs::create_dir_all(path.parent().context("Missing parent")?)?;
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    fs::rename(&tmp, path).context("Cannot atomically save request")?;
    Ok(())
}
fn reserve(data: &Path, manifest: Manifest) -> Result<Manifest> {
    let dir = data.join("requests");
    fs::create_dir_all(&dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(".catalog.lock"))?;
    lock.try_lock_exclusive()
        .context("Request catalog is busy; retry with the same ID")?;
    let path = dir.join(format!("{}.json", manifest.request_id));
    if path.exists() {
        let previous: Manifest = serde_json::from_value(read_json(&path, 4 * 1024 * 1024)?)?;
        if previous.fingerprint != manifest.fingerprint {
            bail!(
                "request-id already used for different parameters, model, materials or output directory"
            );
        }
        return Ok(previous);
    }
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let old: Manifest = serde_json::from_value(read_json(&path, 4 * 1024 * 1024)?)?;
        if manifest.batch
            && (1..=manifest.jobs.len())
                .any(|i| old.request_id == format!("{}-{i}", manifest.request_id))
            || old.batch
                && (1..=old.jobs.len())
                    .any(|i| manifest.request_id == format!("{}-{i}", old.request_id))
        {
            bail!("Request ID collides with a batch child");
        }
    }
    write_json(&path, &manifest)?;
    Ok(manifest)
}

struct Task {
    kind: &'static str,
    batch: bool,
    jobs: Vec<Value>,
    options: RunOptions,
    concurrency: usize,
}
fn task(operation: Operation, cwd: &Path, model: &str) -> Result<Task> {
    let video_batch = matches!(&operation, Operation::VideoBatch(_));
    let (kind, batch, jobs, options, concurrency, base) = match operation {
        Operation::Generate(a) => (
            "image",
            false,
            vec![
                json!({"prompt":prompt_text(&a.prompt,cwd)?,"n":a.n,"size":a.size,"quality":a.quality,"format":a.format}),
            ],
            a.run,
            3,
            cwd.to_path_buf(),
        ),
        Operation::Edit(a) => {
            let mut j = json!({"prompt":prompt_text(&a.prompt,cwd)?,"images":a.image,"n":a.n,"size":a.size,"quality":a.quality});
            if let Some(mask) = a.mask {
                j["mask"] = mask.into();
            }
            ("edit", false, vec![j], a.run, 3, cwd.to_path_buf())
        }
        Operation::Video(a) => {
            let mut j = json!({"prompt":prompt_text(&a.prompt,cwd)?,"model":a.model});
            for (k, v) in [
                ("seconds", a.seconds),
                ("size", a.size),
                ("input_reference", a.reference),
            ] {
                if let Some(v) = v {
                    j[k] = v.into();
                }
            }
            ("video", false, vec![j], a.run, 3, cwd.to_path_buf())
        }
        Operation::Batch(a) | Operation::VideoBatch(a) => {
            let file = absolute(cwd, &a.file);
            let value = read_json(&file, 1024 * 1024)?;
            let jobs = if value.is_array() {
                value.as_array().unwrap().clone()
            } else {
                let object = value
                    .as_object()
                    .context("Batch must be an array or {jobs:[...]}")?;
                if object.keys().any(|k| k != "jobs") {
                    bail!("Batch object only accepts jobs; use --concurrency");
                }
                object
                    .get("jobs")
                    .and_then(Value::as_array)
                    .context("Missing jobs array")?
                    .clone()
            };
            (
                if video_batch { "video" } else { "image" },
                true,
                jobs,
                a.run,
                a.concurrency as usize,
                file.parent()
                    .context("Missing batch directory")?
                    .to_path_buf(),
            )
        }
        _ => bail!("Not a generation operation"),
    };
    if jobs.is_empty() || jobs.len() > 20 {
        bail!("A batch must contain 1–20 jobs");
    }
    let jobs = jobs
        .into_iter()
        .map(|j| normalize(kind, j, &base, model))
        .collect::<Result<Vec<_>>>()?;
    Ok(Task {
        kind,
        batch,
        jobs,
        options,
        concurrency,
    })
}

fn service(
    settings: &Settings,
    data: &Path,
    output: &Path,
    wait: &WaitOptions,
    cancel: Arc<AtomicBool>,
) -> Result<Service> {
    Service::new(
        Config {
            api_key: settings.api_key()?,
            base_url: settings.base_url.clone(),
            image_model: settings.image_model.clone(),
            data_dir: data.to_path_buf(),
            output_dir: output.to_path_buf(),
            timeout: Duration::from_secs_f64(wait.timeout),
            poll_interval: Duration::from_secs_f64(wait.poll_interval),
        },
        cancel,
    )
}
fn job_info(data: &Path, id: &str, full: bool) -> Result<Value> {
    valid_id(id, false)?;
    let manifest: Manifest = serde_json::from_value(read_json(
        &data.join("requests").join(format!("{id}.json")),
        4 * 1024 * 1024,
    )?)?;
    let states = (0..manifest.jobs.len())
        .map(|i| {
            let child = if manifest.batch {
                format!("{id}-{}", i + 1)
            } else {
                id.into()
            };
            let path = data.join("jobs").join(format!("{child}.json"));
            let state = if path.exists() {
                read_json(&path, 128 * 1024 * 1024)
                    .map(|v| v["state"].clone())
                    .unwrap_or(json!("unreadable"))
            } else {
                json!("not-submitted")
            };
            json!({"request_id":child,"state":state})
        })
        .collect::<Vec<_>>();
    let mut value = json!({"request_id":id,"feature":"image-generator","kind":manifest.kind,"batch":manifest.batch,"created_at_unix":manifest.created_at_unix,"states":states});
    if full {
        value["manifest"] = serde_json::to_value(manifest)?;
    }
    Ok(value)
}

fn read_api_key(from_stdin: bool) -> AppResult<String> {
    if from_stdin {
        let mut value = String::new();
        std::io::stdin()
            .lock()
            .take((config::MAX_API_KEY_BYTES + 3) as u64)
            .read_to_string(&mut value)
            .map_err(|_| invalid("Cannot read API Key as UTF-8 from stdin"))?;
        if value.ends_with('\n') {
            value.pop();
            if value.ends_with('\r') {
                value.pop();
            }
        }
        Ok(value)
    } else {
        if !std::io::stdin().is_terminal() {
            return Err(invalid(
                "A terminal is required for hidden input; use config set-key --stdin for automation",
            ));
        }
        eprint!("API Key (hidden): ");
        std::io::stderr().flush().map_err(runtime)?;
        let value = rpassword::read_password()
            .map_err(|_| runtime("Cannot read hidden input from the terminal"))?;
        eprintln!();
        Ok(value)
    }
}

fn operation_scope(operation: &Operation) -> Option<&str> {
    match operation {
        Operation::Generate(_) => Some("generate"),
        Operation::Edit(_) => Some("edit"),
        Operation::Batch(_) => Some("batch"),
        Operation::Video(_) => Some("video"),
        Operation::VideoBatch(_) => Some("video-batch"),
        Operation::Config(ConfigOp::Show { operation }) => operation.as_deref(),
        _ => None,
    }
}
fn manifest_scope(manifest: &Manifest) -> &'static str {
    manifest_task_scope(&manifest.kind, manifest.batch)
}
fn manifest_task_scope(kind: &str, batch: bool) -> &'static str {
    match (kind, batch) {
        ("edit", _) => "edit",
        ("video", true) => "video-batch",
        ("video", false) => "video",
        (_, true) => "batch",
        _ => "generate",
    }
}
fn setup_interactively(cli: &Cli, cwd: &Path) -> AppResult<Value> {
    if cli.json
        || !std::io::stdin().is_terminal()
        || !std::io::stdout().is_terminal()
        || !std::io::stderr().is_terminal()
    {
        return Err(invalid(
            "Interactive setup requires a terminal without --json. Run bmcli setup in a terminal, or use bmcli config init --env-root PATH --data-root PATH and bmcli ig config init for automation.",
        ));
    }
    crate::setup::run(cwd, cli.env_file.as_deref(), cli.data_dir.as_deref()).map_err(runtime)
}
fn public_layout(layout: &crate::paths::Layout) -> Value {
    json!({"status":"ok","global_env_file":layout.bootstrap_file,"env_root":layout.env_root,"data_root":layout.data_root,
        "logto":{"endpoint":layout.logto_endpoint,"client_id":layout.logto_client_id,"resources":layout.logto_resource.split_whitespace().collect::<Vec<_>>()}})
}
fn startup_status(cli: &Cli, cwd: &Path) -> Result<Value> {
    let selected = config::env_path(cwd, cli.env_file.as_deref())?;
    if cli.env_file.is_some()
        && fs::symlink_metadata(&selected)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    {
        let data = cli
            .data_dir
            .as_ref()
            .map(|p| absolute(cwd, p))
            .unwrap_or_else(|| selected.parent().unwrap_or(cwd).join(".bmcli-data"));
        return Ok(
            json!({"status":"needs-configuration","feature":"image-generator","env_file":selected,"data_dir":data,"missing_env":true,"missing_data":!data.is_dir(),"key_configured":false,"next_command":"bmcli setup","interactive":false}),
        );
    }
    let settings = config::inspect(cwd, cli.env_file.as_deref())?;
    let data = cli
        .data_dir
        .as_ref()
        .map(|p| absolute(cwd, p))
        .unwrap_or_else(|| settings.data_dir.clone());
    let missing_env = !settings.env_file.is_file();
    let missing_data = !data.is_dir();
    Ok(
        json!({"status":if missing_env || missing_data {"needs-configuration"}else{"ready"},"feature":"image-generator",
        "env_file":settings.env_file,"data_dir":data,"missing_env":missing_env,"missing_data":missing_data,
        "key_configured":settings.key_source!="missing","next_command":"bmcli setup","interactive":false}),
    )
}

fn execute(cli: Cli, cancel: Arc<AtomicBool>, active_id: &mut Option<String>) -> AppResult<Value> {
    let cwd = std::env::current_dir().map_err(runtime)?;
    if matches!(&cli.feature, Some(Feature::Setup)) {
        return setup_interactively(&cli, &cwd);
    }
    let layout = match cli
        .feature
        .as_ref()
        .ok_or_else(|| invalid("Choose a feature; use bmcli --help"))?
    {
        Feature::ImageGenerator(_) => None,
        _ if cli.env_file.is_some() || cli.data_dir.is_some() => {
            return Err(invalid(
                "Root config/auth/db commands use the global roots. --env-file and --data-dir select media feature settings only.",
            ));
        }
        _ => Some(crate::paths::discover(&cwd).map_err(runtime)?),
    };
    match cli.feature.as_ref().unwrap() {
        Feature::Config(op) => {
            return match op {
                RootConfigOp::Show => Ok(public_layout(layout.as_ref().unwrap())),
                RootConfigOp::Init {
                    env_root,
                    data_root,
                } => {
                    let env_root = absolute(&cwd, env_root);
                    let data_root = absolute(&cwd, data_root);
                    let layout =
                        crate::paths::configure(&cwd, &env_root, &data_root).map_err(runtime)?;
                    fs::create_dir_all(&layout.env_root).map_err(runtime)?;
                    fs::create_dir_all(&layout.data_root).map_err(runtime)?;
                    Ok(public_layout(&layout))
                }
            };
        }
        Feature::Auth(op) => {
            let layout = layout.as_ref().unwrap();
            return match op {
                AuthOp::Login {
                    endpoint,
                    client_id,
                    resources,
                    scopes,
                    timeout,
                    no_browser,
                } => crate::auth::login(
                    layout,
                    crate::auth::LoginOptions {
                        endpoint: endpoint.clone(),
                        client_id: client_id.clone(),
                        resources: resources.clone(),
                        scopes: scopes.clone(),
                        timeout: Duration::from_secs_f64(*timeout),
                        no_browser: *no_browser,
                    },
                    cancel,
                )
                .map_err(runtime),
                AuthOp::Status => crate::auth::status(layout).map_err(runtime),
                AuthOp::Refresh { resource } => {
                    crate::auth::refresh(layout, resource.as_deref(), cancel).map_err(runtime)
                }
                AuthOp::Logout { local_only } => {
                    crate::auth::logout(layout, *local_only).map_err(runtime)
                }
            };
        }
        Feature::Db(op) => {
            let root = &layout.as_ref().unwrap().data_root;
            return match op {
                DbOp::Status => crate::store::status(root).map_err(runtime),
                DbOp::Check => crate::store::check(root).map_err(runtime),
                DbOp::Migrate => {
                    drop(crate::store::Store::open(root).map_err(runtime)?);
                    crate::store::status(root).map_err(runtime)
                }
                DbOp::Backup { output } => {
                    let output = output.as_ref().map(|p| absolute(&cwd, p));
                    let file = crate::store::backup(root, output.as_deref()).map_err(runtime)?;
                    Ok(json!({"status":"completed","backup":file}))
                }
                DbOp::Repair => crate::store::repair(root).map_err(runtime),
                DbOp::Restore { source } => {
                    crate::store::restore(root, &absolute(&cwd, source)).map_err(runtime)
                }
                DbOp::Clear { force } => crate::store::clear(root, *force).map_err(runtime),
            };
        }
        _ => {}
    }
    let Some(Feature::ImageGenerator(feature)) = cli.feature.as_ref() else {
        return Err(invalid("Choose a feature"));
    };
    if matches!(&feature.operation, Some(Operation::Config(ConfigOp::Setup))) {
        return setup_interactively(&cli, &cwd);
    }
    let Some(Feature::ImageGenerator(feature)) = cli.feature else {
        return Err(invalid("Choose a feature"));
    };
    let operation = feature
        .operation
        .ok_or_else(|| invalid("Choose an operation; use bmcli ig --help"))?;
    let operation = match operation {
        Operation::Config(ConfigOp::Init {
            base_url,
            image_model,
        }) => {
            config::configure(
                &cwd,
                cli.env_file.as_deref(),
                base_url.as_deref(),
                image_model.as_deref(),
            )
            .map_err(runtime)?;
            let current = config::inspect(&cwd, cli.env_file.as_deref()).map_err(runtime)?;
            return Ok(json!({"status":"configured","env_file":current.env_file}));
        }
        Operation::Config(ConfigOp::SetKey { stdin, operation }) => {
            let key = read_api_key(stdin)?;
            let path = if let Some(operation) = operation {
                config::set_key_for_operation(&cwd, &operation, &key)
            } else {
                config::set_key(&cwd, cli.env_file.as_deref(), &key)
            }
            .map_err(runtime)?;
            return Ok(
                json!({"status":"configured","feature":"image-generator","env_file":path,"key_configured":true}),
            );
        }
        operation => operation,
    };
    let settings =
        config::inspect_for_operation(&cwd, cli.env_file.as_deref(), operation_scope(&operation))
            .map_err(runtime)?;
    let data = cli
        .data_dir
        .as_ref()
        .map(|p| absolute(&cwd, p))
        .unwrap_or_else(|| settings.data_dir.clone());
    match operation {
        Operation::Config(ConfigOp::Show { .. }) => {
            let mut value = settings.public_json();
            value["data_dir"] = json!(data);
            Ok(value)
        }
        Operation::Doctor { check_api } => {
            let mut value = settings.public_json();
            value["data_dir"] = json!(data);
            if check_api {
                let wait = WaitOptions {
                    timeout: 15.,
                    poll_interval: 5.,
                    dry_run: false,
                };
                value["api"] = service(&settings, &data, &data.join("outputs"), &wait, cancel)
                    .and_then(|s| s.doctor())
                    .map_err(runtime)?;
            } else if settings.key_source == "missing" {
                value["status"] = json!("needs-configuration");
            }
            Ok(value)
        }
        Operation::Jobs(JobsOp::Show { id }) => job_info(&data, &id, true).map_err(invalid),
        Operation::Jobs(JobsOp::List) => {
            let dir = data.join("requests");
            let mut ids = Vec::new();
            if dir.exists() {
                for item in fs::read_dir(dir).map_err(runtime)? {
                    let path = item.map_err(runtime)?.path();
                    if path.extension().and_then(|x| x.to_str()) == Some("json") {
                        ids.push(path.file_stem().unwrap().to_string_lossy().into_owned());
                    }
                }
            }
            ids.sort();
            let jobs = ids
                .iter()
                .map(|id| job_info(&data, id, false))
                .collect::<Result<Vec<_>>>()
                .map_err(runtime)?;
            Ok(json!({"status":"ok","feature":"image-generator","jobs":jobs}))
        }
        Operation::Resume(a) => {
            valid_id(&a.id, false).map_err(invalid)?;
            *active_id = Some(a.id.clone());
            let mut manifest: Manifest = serde_json::from_value(
                read_json(
                    &data.join("requests").join(format!("{}.json", a.id)),
                    4 * 1024 * 1024,
                )
                .map_err(invalid)?,
            )
            .map_err(invalid)?;
            validate_manifest(&manifest, &a.id).map_err(invalid)?;
            let mut settings = config::inspect_for_operation(
                &cwd,
                cli.env_file.as_deref(),
                Some(manifest_scope(&manifest)),
            )
            .map_err(runtime)?;
            if manifest.base_url != settings.base_url {
                return Err(invalid(
                    "Restore the original endpoint and image model before resuming",
                ));
            }
            if manifest.kind != "video" {
                if settings.image_model != crate::models::AUTO_IMAGE_MODEL
                    && manifest.image_model != settings.image_model
                {
                    return Err(invalid("Restore the original image model before resuming"));
                }
                settings.image_model =
                    if a.wait.dry_run && manifest.image_model == crate::models::AUTO_IMAGE_MODEL {
                        manifest.image_model.clone()
                    } else {
                        concrete_image_model(&manifest.image_model).map_err(invalid)?
                    };
            }
            manifest.jobs = manifest
                .jobs
                .into_iter()
                .map(|j| normalize(&manifest.kind, j, &cwd, &settings.image_model))
                .collect::<Result<Vec<_>>>()
                .map_err(invalid)?;
            let resumable = (0..manifest.jobs.len())
                .map(|i| {
                    data.join("jobs")
                        .join(format!(
                            "{}.json",
                            if manifest.batch {
                                format!("{}-{}", a.id, i + 1)
                            } else {
                                a.id.clone()
                            }
                        ))
                        .exists()
                })
                .collect::<Vec<_>>();
            let sources = check_local(&manifest.jobs, &resumable).map_err(invalid)?;
            if sources
                .iter()
                .any(|(path, hash)| manifest.sources.get(path) != Some(hash))
            {
                return Err(invalid(
                    "Reference material changed; restore the original file before resuming",
                ));
            }
            run_manifest(
                manifest,
                a.wait,
                &settings,
                &data,
                cancel,
                false,
                cli.env_file.is_some(),
            )
        }
        op => {
            let mut settings = settings;
            let t = task(op, &cwd, &settings.image_model).map_err(invalid)?;
            let id = t
                .options
                .request_id
                .clone()
                .unwrap_or_else(|| format!("{}-{}", t.kind, Uuid::new_v4()));
            valid_id(&id, t.batch).map_err(invalid)?;
            *active_id = Some(id.clone());
            let sources = check_local(&t.jobs, &[]).map_err(invalid)?;
            let output = t
                .options
                .output_dir
                .as_ref()
                .map(|p| absolute(&cwd, p))
                .unwrap_or_else(|| {
                    data.join(manifest_task_scope(t.kind, t.batch))
                        .join("outputs")
                });
            let saved_path = data.join("requests").join(format!("{id}.json"));
            let saved = if settings.image_model == crate::models::AUTO_IMAGE_MODEL
                && t.kind != "video"
                && !t.options.wait.dry_run
                && saved_path.exists()
            {
                let saved: Manifest = serde_json::from_value(
                    read_json(&saved_path, 4 * 1024 * 1024).map_err(invalid)?,
                )
                .map_err(invalid)?;
                validate_manifest(&saved, &id).map_err(invalid)?;
                if saved.base_url != settings.base_url {
                    return Err(invalid(
                        "Restore the original endpoint before reusing a request ID",
                    ));
                }
                concrete_image_model(&saved.image_model).map_err(invalid)?;
                Some(saved)
            } else {
                None
            };
            let resolved = request_image_model(
                &settings.image_model,
                t.kind,
                t.options.wait.dry_run,
                saved.as_ref().map(|manifest| manifest.image_model.as_str()),
                || {
                    service(&settings, &data, &output, &t.options.wait, cancel.clone())?
                        .resolve_image_model()
                },
            )
            .map_err(runtime)?;
            settings.image_model = resolved;
            let spec = json!({"feature":"image-generator","kind":t.kind,"batch":t.batch,"jobs":t.jobs,"sources":sources,"base_url":settings.base_url,"image_model":settings.image_model,"output_dir":output});
            let manifest = Manifest {
                version: 2,
                feature: "image-generator".into(),
                request_id: id,
                created_at_unix: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                kind: t.kind.into(),
                batch: t.batch,
                jobs: t.jobs,
                sources,
                base_url: settings.base_url.clone(),
                image_model: settings.image_model.clone(),
                output_dir: output,
                concurrency: t.concurrency,
                fingerprint: sha(&serde_json::to_vec(&spec).map_err(runtime)?),
            };
            run_manifest(
                manifest,
                t.options.wait,
                &settings,
                &data,
                cancel,
                true,
                cli.env_file.is_some(),
            )
        }
    }
}
fn run_manifest(
    manifest: Manifest,
    wait: WaitOptions,
    settings: &Settings,
    data: &Path,
    cancel: Arc<AtomicBool>,
    new: bool,
    explicit_env_file: bool,
) -> AppResult<Value> {
    if wait.dry_run {
        return Ok(
            json!({"status":"dry-run","request_id":manifest.request_id,"manifest":manifest,"note":"Local settings checked; no credentials sent, no network calls and no request saved. Remote references are checked during execution."}),
        );
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(runtime("Interrupted before submission"));
    }
    let s =
        service(settings, data, &manifest.output_dir, &wait, cancel.clone()).map_err(runtime)?;
    let manifest = if new {
        reserve(data, manifest).map_err(invalid)?
    } else {
        manifest
    };
    let env_argument = if explicit_env_file {
        format!(" --env-file \"{}\"", settings.env_file.display())
    } else {
        String::new()
    };
    eprintln!(
        "Request {}: running. Resume: bmcli ig resume {} --data-dir \"{}\"{env_argument}",
        manifest.request_id,
        manifest.request_id,
        data.display(),
    );
    let mut result = if manifest.batch {
        s.batch(
            &manifest.kind,
            &manifest.jobs,
            &manifest.request_id,
            manifest.concurrency,
        )
    } else {
        s.run(&manifest.kind, &manifest.jobs[0], &manifest.request_id)
    }
    .map_err(runtime)?;
    result["request_id"] = json!(manifest.request_id);
    result["feature"] = json!("image-generator");
    Ok(result)
}
fn all_saved(result: &Value) -> bool {
    if let Some(items) = result["results"].as_array() {
        return !items.is_empty()
            && items
                .iter()
                .all(|x| x["status"] == "completed" && all_saved(x));
    }
    result["artifacts"].as_array().is_some_and(|items| {
        !items.is_empty()
            && items
                .iter()
                .all(|x| x["path"].is_string() && x.get("download_error").is_none())
    })
}
fn display(value: &Value) {
    if let Some(id) = value["request_id"].as_str() {
        println!("Request: {id}");
    }
    if let Some(status) = value["status"].as_str() {
        println!("Status: {status}");
    }
    if let Some(items) = value["artifacts"].as_array() {
        for item in items {
            if let Some(path) = item["path"].as_str() {
                println!("File: {path}");
            } else {
                println!("Save failed: {}", item["download_error"]);
            }
        }
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(value).unwrap_or_default()
        );
    }
}

pub fn run<I, T>(args: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let args = args.into_iter().map(Into::into).collect::<Vec<OsString>>();
    let json_output = args.iter().any(|a| a == "--json");
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => {
            let exit = error.exit_code();
            if exit == 0 {
                print!("{error}");
            } else if json_output {
                println!(
                    "{}",
                    json!({"status":"failed","error":{"code":"INVALID_ARGUMENT","message":error.to_string()}})
                );
            } else {
                eprint!("{error}");
            }
            return exit;
        }
    };
    let no_action = cli.feature.is_none()
        || matches!(
            &cli.feature,
            Some(Feature::ImageGenerator(ImageGenerator { operation: None }))
        );
    if no_action {
        let cwd = match std::env::current_dir() {
            Ok(cwd) => cwd,
            Err(_) => {
                eprintln!("Cannot determine current directory");
                return 1;
            }
        };
        let state = startup_status(&cli, &cwd);
        if json_output {
            return match state {
                Ok(value) => {
                    let missing = value["status"] == "needs-configuration";
                    println!("{value}");
                    if missing { 1 } else { 0 }
                }
                Err(_) => {
                    println!(
                        "{}",
                        json!({"status":"failed","error":{"code":"CONFIGURATION_ERROR","message":"Cannot load configuration. Run bmcli config show or inspect the selected .env files."},"next_command":"bmcli setup"})
                    );
                    1
                }
            };
        }
        if state
            .as_ref()
            .is_ok_and(|value| value["status"] == "needs-configuration")
            && std::io::stdin().is_terminal()
            && std::io::stdout().is_terminal()
            && std::io::stderr().is_terminal()
        {
            return match setup_interactively(&cli, &cwd) {
                Ok(value) => {
                    display(&value);
                    0
                }
                Err(error) => {
                    eprintln!("Error: {}", error.message);
                    error.exit
                }
            };
        }
        if state
            .as_ref()
            .is_ok_and(|value| value["status"] == "needs-configuration")
        {
            eprintln!(
                "Configuration is incomplete. Run bmcli setup in a terminal to choose env/data roots, or use bmcli config init --env-root PATH --data-root PATH and bmcli ig config init."
            );
        } else if state.is_err() {
            eprintln!(
                "Cannot load configuration. Inspect the selected .env files or run bmcli config show."
            );
        }
    }
    if cli.feature.is_none() {
        let _ = Cli::command().print_help();
        println!();
        return 0;
    }
    if matches!(
        &cli.feature,
        Some(Feature::ImageGenerator(ImageGenerator { operation: None }))
    ) {
        let mut cmd = Cli::command();
        let _ = cmd
            .find_subcommand_mut("image-generator")
            .unwrap()
            .print_help();
        println!();
        return 0;
    }
    if matches!(
        &cli.feature,
        Some(Feature::ImageGenerator(ImageGenerator {
            operation: Some(Operation::Mcp)
        }))
    ) {
        return match std::env::current_exe().and_then(|exe| {
            crate::mcp::serve(&exe, cli.data_dir.as_deref(), cli.env_file.as_deref())
                .map_err(std::io::Error::other)
        }) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("MCP server error: {error}");
                1
            }
        };
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    let _ = ctrlc::set_handler(move || signal.store(true, Ordering::SeqCst));
    let redaction = std::env::current_dir().ok().and_then(|cwd| {
        let Some(Feature::ImageGenerator(feature)) = &cli.feature else {
            return None;
        };
        let operation = feature.operation.as_ref()?;
        let scope = if let Operation::Resume(args) = operation {
            valid_id(&args.id, false).ok()?;
            let current = config::inspect(&cwd, cli.env_file.as_deref()).ok()?;
            let data = cli
                .data_dir
                .as_ref()
                .map(|p| absolute(&cwd, p))
                .unwrap_or(current.data_dir);
            let manifest: Manifest = serde_json::from_value(
                read_json(
                    &data.join("requests").join(format!("{}.json", args.id)),
                    4 * 1024 * 1024,
                )
                .ok()?,
            )
            .ok()?;
            Some(manifest_scope(&manifest))
        } else {
            operation_scope(operation)
        };
        config::inspect_for_operation(&cwd, cli.env_file.as_deref(), scope).ok()
    });
    let mut id = None;
    match execute(cli, cancel.clone(), &mut id) {
        Ok(value) => {
            let exit = if cancel.load(Ordering::SeqCst) {
                130
            } else if value["status"] == "failed" || value["status"] == "needs-configuration" {
                1
            } else if value.get("artifacts").is_some() || value.get("results").is_some() {
                if all_saved(&value) { 0 } else { 3 }
            } else {
                0
            };
            if json_output {
                println!("{value}");
            } else {
                display(&value);
            }
            exit
        }
        Err(error) => {
            let interrupted = cancel.load(Ordering::SeqCst);
            let message = if interrupted {
                if id.is_some() {
                    "Stopped local waiting; the remote task may continue. Resume using the same ID."
                        .into()
                } else {
                    "Operation interrupted locally; no successful completion was assumed.".into()
                }
            } else {
                redaction
                    .as_ref()
                    .map(|settings| settings.redact(&error.message))
                    .unwrap_or(error.message)
            };
            let mut value = json!({"status":"failed","error":{"code":if interrupted{"INTERRUPTED"}else{error.code},"message":message}});
            if let Some(id) = id {
                value["request_id"] = id.into();
            }
            if json_output {
                println!("{value}");
            } else {
                eprintln!(
                    "Error: {}",
                    value["error"]["message"].as_str().unwrap_or_default()
                );
            }
            if interrupted { 130 } else { error.exit }
        }
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn fresh_image_and_edit_resolve_exactly_once() {
        for kind in ["image", "edit"] {
            let calls = Cell::new(0);
            let model = request_image_model("auto", kind, false, None, || {
                calls.set(calls.get() + 1);
                Ok("gpt-image-2.6-sunburst".into())
            })
            .unwrap();
            assert_eq!(model, "gpt-image-2.6-sunburst");
            assert_eq!(calls.get(), 1);
        }
    }

    #[test]
    fn dry_runs_saved_models_explicit_models_and_videos_never_discover() {
        for (configured, kind, dry_run, saved, expected) in [
            ("auto", "image", true, None, "auto"),
            ("auto", "edit", true, None, "auto"),
            ("auto", "image", false, Some("gpt-image-2"), "gpt-image-2"),
            (
                "auto",
                "edit",
                false,
                Some("gpt-image-2.5"),
                "gpt-image-2.5",
            ),
            ("gpt-image-2", "image", false, None, "gpt-image-2"),
            ("auto", "video", false, None, "auto"),
        ] {
            assert_eq!(
                request_image_model(configured, kind, dry_run, saved, || panic!(
                    "model discovery must not run"
                ))
                .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn an_unresolved_or_invalid_saved_model_cannot_be_selected_again() {
        for saved in ["auto", "", "invalid\nmodel", " gpt-image-2"] {
            assert!(
                request_image_model("auto", "image", false, Some(saved), || panic!(
                    "saved request must not be rediscovered"
                ))
                .is_err()
            );
        }
        assert!(request_image_model("auto", "image", false, None, || Ok("auto".into())).is_err());
    }
}
