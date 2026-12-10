//! Synchronous media transport with durable submission journals.
//! A lost POST response is deliberately never retried automatically.
use crate::config::Config;
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use fs2::FileExt;
#[cfg(test)]
use reqwest::blocking::Request;
use reqwest::blocking::{Client, RequestBuilder, multipart};
#[cfg(test)]
use reqwest::header::AUTHORIZATION;
use reqwest::header::{CONTENT_TYPE, LOCATION, RETRY_AFTER};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use url::Url;
use uuid::Uuid;

const MIB: usize = 1024 * 1024;
const IMAGE_LIMIT: usize = 25 * MIB;
const VIDEO_LIMIT: usize = 512 * MIB;
const API_LIMIT: usize = 100 * MIB;
const STOPPED: &str = "已停止本地等待；远端任务可能继续运行。请使用同一 ID 恢复。";

fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes.as_ref()))
}
fn fingerprint(value: &Value) -> String {
    digest(serde_json::to_vec(value).expect("JSON value serialization"))
}
fn id_check(id: &str, max: usize) -> Result<()> {
    if id.is_empty()
        || id.len() > max
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        bail!("任务 ID 需为 1–{max} 位字母、数字、下划线或连字符。");
    }
    Ok(())
}
fn text<'a>(input: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    let value = input
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("{key} 必须为文本。"))?;
    if value.trim().is_empty() || value.chars().count() > max {
        bail!("{key} 必须为 1–{max} 字符的文本。");
    }
    Ok(value)
}
fn image_size(value: &str) -> Result<()> {
    if value == "auto" {
        return Ok(());
    }
    let dimensions = value
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<u64>().ok()?, h.parse::<u64>().ok()?)));
    let (w, h) =
        dimensions.ok_or_else(|| anyhow!("图片 size 应为 auto 或 宽x高，例如 1536x1024。"))?;
    if w == 0
        || h == 0
        || w > 3840
        || h > 3840
        || w % 16 != 0
        || h % 16 != 0
        || w.max(h) > 3 * w.min(h)
        || !(655360..=8294400).contains(&(w * h))
    {
        bail!("图片尺寸需为 16 的倍数，最大边 3840，比例不超过 3:1，总像素 655360–8294400。");
    }
    Ok(())
}

pub fn validate(kind: &str, input: &Value, image_model: &str) -> Result<()> {
    if !["image", "edit", "video"].contains(&kind) {
        bail!("kind 必须是 image、edit 或 video。");
    }
    if !input.is_object() {
        bail!("任务必须为对象。");
    }
    text(input, "prompt", 32000)?;
    if kind == "video" {
        let model = text(input, "model", 128)?;
        if model.starts_with("gpt-image") {
            bail!("图片模型不能生成视频，请指定账户支持的视频模型。");
        }
        if let Some(seconds) = input.get("seconds") {
            let raw = seconds
                .as_str()
                .ok_or_else(|| anyhow!("seconds 必须是正整数字符串，例如 8。"))?;
            if raw.is_empty()
                || raw.starts_with('0')
                || !raw.bytes().all(|c| c.is_ascii_digit())
                || raw.parse::<u64>().ok().filter(|n| *n > 0).is_none()
            {
                bail!("seconds 必须是正整数字符串，例如 8。");
            }
        }
        if input.get("size").is_some() {
            text(input, "size", 40)?;
        }
        if input.get("input_reference").is_some() {
            text(input, "input_reference", 8000)?;
        }
    } else {
        if let Some(model) = input.get("model")
            && model.as_str() != Some(image_model)
        {
            bail!("图片模型必须与配置一致。");
        }
        if let Some(n) = input.get("n")
            && n.as_u64().filter(|n| (1..=10).contains(n)).is_none()
        {
            bail!("n 必须是 1–10 的整数。");
        }
        image_size(input.get("size").and_then(Value::as_str).unwrap_or("auto"))?;
        if input.get("size").is_some_and(|s| !s.is_string()) {
            bail!("size 必须为文本。");
        }
        for (key, choices) in [
            ("quality", &["auto", "low", "medium", "high"][..]),
            ("format", &["png", "jpeg", "webp"][..]),
        ] {
            if let Some(value) = input.get(key)
                && !value.as_str().is_some_and(|s| choices.contains(&s))
            {
                bail!("{key} 无效。");
            }
        }
        if kind == "edit" {
            let images = input
                .get("images")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow!("images 需要 1–16 张图片。"))?;
            if images.is_empty() || images.len() > 16 {
                bail!("images 需要 1–16 张图片。");
            }
            for image in images {
                if image
                    .as_str()
                    .is_none_or(|s| s.trim().is_empty() || s.len() > 8000)
                {
                    bail!("图片路径或 HTTPS 地址无效。");
                }
            }
            if input.get("mask").is_some() {
                text(input, "mask", 8000)?;
            }
        }
    }
    Ok(())
}

fn image_type(bytes: &[u8]) -> Result<(&'static str, &'static str)> {
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok(("image/png", ".png"))
    } else if bytes.starts_with(&[255, 216, 255]) {
        Ok(("image/jpeg", ".jpg"))
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Ok(("image/webp", ".webp"))
    } else {
        bail!("图片内容不是 PNG、JPEG 或 WebP。");
    }
}
fn secure_url(value: &str) -> Result<Url> {
    let url = Url::parse(value).context("HTTPS 地址无效。")?;
    let supplied_authority = value
        .split_once("://")
        .map(|(_, tail)| tail.split(['/', '?', '#']).next().unwrap_or(""));
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || supplied_authority.is_some_and(|authority| authority.contains('@'))
        || url.host_str().is_none()
    {
        bail!("媒体地址必须使用 HTTPS，且不能包含账号或密码。");
    }
    Ok(url)
}
fn save_json(file: &Path, value: &Value) -> Result<()> {
    fs::create_dir_all(file.parent().context("任务记录路径无效。")?)?;
    let temp = file.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&temp)?;
    let result = (|| {
        out.write_all(&serde_json::to_vec(value)?)?;
        out.sync_all()?;
        drop(out);
        replace_file(&temp, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
fn replace_file(temp: &Path, target: &Path) -> Result<()> {
    // std::fs::rename atomically replaces regular files on supported Windows/Unix targets.
    fs::rename(temp, target).context("无法原子保存任务记录或媒体文件。")
}
fn read_json(file: &Path) -> Result<Option<Value>> {
    match fs::read(file) {
        Ok(bytes) => Ok(Some(
            serde_json::from_slice(&bytes).context("任务记录损坏，已阻止重复提交。")?,
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
struct JobLock(File);
impl Drop for JobLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.0);
    }
}
#[derive(Clone)]
struct FilePart {
    name: String,
    bytes: Vec<u8>,
    mime: &'static str,
    extension: &'static str,
}
struct WireResponse {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}
#[derive(Debug)]
struct ApiFailure {
    message: String,
    definitive: bool,
}
impl std::fmt::Display for ApiFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ApiFailure {}
struct Permit<'a>(&'a Service);
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut n = self.0.active.lock().unwrap_or_else(|e| e.into_inner());
        *n -= 1;
        self.0.available.notify_one();
    }
}
#[cfg(test)]
type TestTransport = Arc<dyn Fn(Request) -> Result<WireResponse> + Send + Sync>;

pub struct Service {
    config: Config,
    client: Client,
    cancel: Arc<AtomicBool>,
    active: Mutex<usize>,
    available: Condvar,
    #[cfg(test)]
    transport: Option<TestTransport>,
}

impl Service {
    pub fn new(mut config: Config, cancel: Arc<AtomicBool>) -> Result<Self> {
        config.base_url = crate::config::normalize_base_url(&config.base_url)?;
        if config.api_key.trim().is_empty() {
            bail!("尚未配置媒体服务 API Key。");
        }
        if config.timeout.is_zero() || config.poll_interval.is_zero() {
            bail!("超时和查询间隔必须大于零。");
        }
        let client = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(config.timeout)
            .build()?;
        Ok(Self {
            config,
            client,
            cancel,
            active: Mutex::new(0),
            available: Condvar::new(),
            #[cfg(test)]
            transport: None,
        })
    }
    fn check(&self, deadline: Instant) -> Result<()> {
        if self.cancel.load(Ordering::SeqCst) {
            bail!(STOPPED);
        }
        if Instant::now() >= deadline {
            bail!("本地等待超时；已提交的远端任务可能继续运行，请使用同一 ID 恢复。");
        }
        Ok(())
    }
    fn wait(&self, duration: Duration, deadline: Instant) -> Result<()> {
        let until = Instant::now() + duration;
        loop {
            self.check(deadline)?;
            let now = Instant::now();
            if now >= until {
                return Ok(());
            }
            std::thread::sleep(
                (until - now)
                    .min(Duration::from_millis(100))
                    .min(deadline.saturating_duration_since(now)),
            );
        }
    }
    fn permit(&self, deadline: Instant) -> Result<Permit<'_>> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= 3 {
            self.check(deadline)?;
            active = self
                .available
                .wait_timeout(active, Duration::from_millis(100))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        self.check(deadline)?;
        *active += 1;
        Ok(Permit(self))
    }
    fn lock(&self, key: &str) -> Result<JobLock> {
        let dir = self.config.data_dir.join("locks");
        fs::create_dir_all(&dir)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(format!("{key}.lock")))?;
        file.try_lock_exclusive()
            .context("同一任务正在由另一进程处理，请稍后使用相同 ID 恢复。")?;
        Ok(JobLock(file))
    }
    fn task_fingerprint(&self, kind: &str, input: &Value) -> String {
        fingerprint(
            &json!({"kind":kind,"input":input,"image_model":if kind=="video" {Value::Null}else{json!(self.config.image_model)},"endpoint":self.config.base_url,"credential":digest(self.config.api_key.as_bytes())}),
        )
    }
    fn safe_error(&self, error: &anyhow::Error) -> String {
        let raw: String = error
            .to_string()
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let clean = if self.config.api_key.is_empty() {
            raw
        } else {
            raw.replace(&self.config.api_key, "[REDACTED]")
        };
        clean.chars().take(600).collect()
    }
    fn server_error_fields(&self, data: &Value) -> String {
        let key = self.config.api_key.to_ascii_lowercase();
        ["code", "type", "param"]
            .into_iter()
            .filter_map(|field| {
                let value = data.get("error")?.get(field)?.as_str()?;
                // These fields are identifiers, never free-form messages. Reject
                // unexpected values rather than printing or truncating secrets.
                let lower = value.to_ascii_lowercase();
                if value.is_empty()
                    || value.len() > 80
                    || !value
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.:-[]".contains(&c))
                    || (!key.is_empty() && lower.contains(&key))
                    || lower.starts_with("sk-")
                    || lower.starts_with("sk_")
                    || lower.starts_with("bearer")
                {
                    return None;
                }
                Some(format!("{field}={value}"))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
    fn send(
        &self,
        builder: RequestBuilder,
        deadline: Instant,
        limit: usize,
    ) -> Result<WireResponse> {
        self.check(deadline)?;
        let request = builder
            .timeout(deadline.saturating_duration_since(Instant::now()))
            .build()?;
        #[cfg(test)]
        if let Some(transport) = &self.transport {
            let response = transport(request)?;
            self.check(deadline)?;
            if response.body.len() > limit {
                bail!("响应文件超过大小限制。");
            }
            return Ok(response);
        }
        let mut response = self.client.execute(request)?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| {
                v.to_str()
                    .ok()
                    .map(|s| (k.as_str().to_owned(), s.to_owned()))
            })
            .collect();
        if response
            .content_length()
            .is_some_and(|size| size > limit as u64)
        {
            bail!("响应文件超过大小限制。");
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 65536];
        loop {
            self.check(deadline)?;
            let count = response.read(&mut chunk)?;
            if count == 0 {
                break;
            }
            if body.len() + count > limit {
                bail!("响应文件超过大小限制。");
            }
            body.extend_from_slice(&chunk[..count]);
        }
        self.check(deadline)?;
        Ok(WireResponse {
            status,
            headers,
            body,
        })
    }
    fn decode(&self, response: WireResponse, method: &str, path: &str) -> Result<Value> {
        if !(200..300).contains(&response.status) {
            let data: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
            let quota = matches!(
                data.pointer("/error/code").and_then(Value::as_str),
                Some("local:insufficient_quota" | "insufficient_quota")
            );
            let reason = if quota {
                "账户可用额度不足。"
            } else if response.status == 401 {
                "API Key 无效。"
            } else if response.status == 429 {
                "请求限流，请降低并发。"
            } else if response.status == 404 {
                "请确认 BMCLI_BASE_URL 支持该接口，并核对 BMCLI_IMAGE_MODEL 与账户权限；可运行 bmcli ig doctor --check-api 检查配置模型是否在列表中。"
            } else {
                "请求未成功。"
            };
            // Never echo task IDs or arbitrary paths returned by the service.
            let route = match path {
                "/v1/images/generations" | "/v1/images/edits" | "/v1/videos" | "/v1/models" => path,
                _ if path.starts_with("/v1/videos/") => "/v1/videos/{id}",
                _ => "<API path>",
            };
            let method = if method == "POST" { "POST" } else { "GET" };
            let fields = self.server_error_fields(&data);
            let fields = if fields.is_empty() {
                String::new()
            } else {
                format!("；{fields}")
            };
            return Err(ApiFailure {
                message: format!(
                    "媒体服务 HTTP {}：{}{}（{method} {route}{fields}）",
                    response.status,
                    reason,
                    if method == "POST" {
                        "未自动重复提交。"
                    } else {
                        ""
                    }
                ),
                definitive: quota || response.status == 401,
            }
            .into());
        }
        let data: Value = serde_json::from_slice(&response.body)
            .context("媒体服务返回非 JSON 数据，提交结果可能未知。")
            .map_err(|_| anyhow!("媒体服务返回非 JSON 数据，提交结果可能未知。"))?;
        if !data.is_object() || data.get("error").is_some_and(|v| !v.is_null()) {
            bail!("媒体服务返回生成错误或无效数据，请检查账户、模型权限及任务状态。");
        }
        Ok(data)
    }
    fn post(&self, path: &str, builder: RequestBuilder, deadline: Instant) -> Result<Value> {
        let response = self
            .send(
                builder.bearer_auth(&self.config.api_key),
                deadline,
                API_LIMIT,
            )
            .map_err(|_| anyhow!("提交响应未收到，结果未知；为避免重复计费不会自动重新提交。"))?;
        self.decode(response, "POST", path)
    }
    fn get_api(&self, path: &str, deadline: Instant) -> Result<Value> {
        for attempt in 0..=3 {
            self.check(deadline)?;
            let response = self.send(
                self.client
                    .get(format!("{}{path}", self.config.base_url))
                    .bearer_auth(&self.config.api_key),
                deadline,
                API_LIMIT,
            );
            match response {
                Ok(r) if (r.status == 429 || r.status >= 500) && attempt < 3 => {
                    let retry = r
                        .headers
                        .get(RETRY_AFTER.as_str())
                        .and_then(|s| s.parse::<u64>().ok())
                        .filter(|n| *n > 0)
                        .map(Duration::from_secs)
                        .unwrap_or(Duration::from_secs(1 << attempt))
                        .min(Duration::from_secs(30));
                    self.wait(retry, deadline)?;
                }
                Ok(r) => return self.decode(r, "GET", path),
                Err(_) if attempt < 3 => self.wait(Duration::from_secs(1 << attempt), deadline)?,
                Err(_) => bail!("媒体服务查询连接失败；请使用相同 ID 恢复。"),
            }
        }
        unreachable!()
    }
    fn download(
        &self,
        value: &str,
        auth: bool,
        deadline: Instant,
        limit: usize,
    ) -> Result<WireResponse> {
        let mut url = secure_url(value)?;
        let mut authenticated = auth;
        for redirects in 0..=5 {
            let mut builder = self.client.get(url.clone());
            if authenticated {
                builder = builder.bearer_auth(&self.config.api_key);
            }
            let response = self.send(builder, deadline, limit)?;
            if (300..400).contains(&response.status) {
                if redirects == 5 {
                    bail!("媒体下载重定向次数过多。");
                }
                let location = response
                    .headers
                    .get(LOCATION.as_str())
                    .context("下载重定向缺少目标地址。")?;
                url = secure_url(url.join(location)?.as_str())?;
                authenticated = false;
                continue;
            }
            if response.status != 200 {
                bail!("媒体下载失败（HTTP {}）。", response.status);
            }
            return Ok(response);
        }
        unreachable!()
    }
    fn source(&self, value: &str, mask: bool, deadline: Instant) -> Result<FilePart> {
        self.check(deadline)?;
        let limit = if mask { 4 * MIB } else { IMAGE_LIMIT };
        let bytes = if value.to_ascii_lowercase().starts_with("https://") {
            self.download(value, false, deadline, limit)?.body
        } else {
            let path = Path::new(value);
            if !path.is_absolute() {
                bail!("本地图片必须使用绝对路径；远程图片必须使用 HTTPS。");
            }
            let meta = fs::metadata(path).context("参考素材不存在或无法读取。")?;
            if !meta.is_file() || meta.len() >= limit as u64 {
                bail!("参考图片或蒙版超过大小限制。");
            }
            fs::read(path).context("参考素材无法读取。")?
        };
        if bytes.len() >= limit {
            bail!("参考图片须小于25MB，PNG蒙版须小于4MB。");
        }
        let (mime, extension) = image_type(&bytes)?;
        if mask && mime != "image/png" {
            bail!("蒙版必须为 PNG，透明区为编辑区域。");
        }
        Ok(FilePart {
            name: String::new(),
            bytes,
            mime,
            extension,
        })
    }
    fn references(&self, kind: &str, input: &Value, deadline: Instant) -> Result<Vec<FilePart>> {
        let mut files = Vec::new();
        if kind == "edit" {
            let images = input["images"].as_array().context("images 无效。")?;
            for value in images {
                let mut file =
                    self.source(value.as_str().context("图片路径无效。")?, false, deadline)?;
                file.name = if images.len() == 1 {
                    "image"
                } else {
                    "image[]"
                }
                .into();
                files.push(file);
            }
            if let Some(mask) = input.get("mask").and_then(Value::as_str) {
                let mut file = self.source(mask, true, deadline)?;
                if files[0].mime == "image/png" && files[0].bytes[16..24] != file.bytes[16..24] {
                    bail!("蒙版与首张图片尺寸必须一致。");
                }
                file.name = "mask".into();
                files.push(file);
            }
        } else if kind == "video"
            && let Some(value) = input.get("input_reference").and_then(Value::as_str)
        {
            let mut file = self.source(value, false, deadline)?;
            file.name = "input_reference".into();
            files.push(file);
        }
        Ok(files)
    }
    fn form(&self, kind: &str, input: &Value, files: Vec<FilePart>) -> Result<multipart::Form> {
        let mut form = multipart::Form::new()
            .text(
                "model",
                if kind == "edit" {
                    self.config.image_model.clone()
                } else {
                    input["model"].as_str().context("model 无效。")?.to_owned()
                },
            )
            .text(
                "prompt",
                input["prompt"]
                    .as_str()
                    .context("prompt 无效。")?
                    .to_owned(),
            );
        if kind == "edit" {
            form = form
                .text(
                    "n",
                    input
                        .get("n")
                        .and_then(Value::as_u64)
                        .unwrap_or(1)
                        .to_string(),
                )
                .text(
                    "size",
                    input
                        .get("size")
                        .and_then(Value::as_str)
                        .unwrap_or("auto")
                        .to_owned(),
                )
                .text(
                    "quality",
                    input
                        .get("quality")
                        .and_then(Value::as_str)
                        .unwrap_or("auto")
                        .to_owned(),
                )
                .text("response_format", "url");
        } else {
            for key in ["seconds", "size"] {
                if let Some(value) = input.get(key).and_then(Value::as_str) {
                    form = form.text(key, value.to_owned());
                }
            }
        }
        for file in files {
            let part = multipart::Part::bytes(file.bytes)
                .file_name(format!("image{}", file.extension))
                .mime_str(file.mime)?;
            form = form.part(file.name, part);
        }
        Ok(form)
    }
    fn cache_valid(&self, kind: &str, result: &Value, id: &str) -> bool {
        let Some(items) = result.get("artifacts").and_then(Value::as_array) else {
            return false;
        };
        if items.is_empty() {
            return false;
        }
        for item in items {
            let Some(path) = item.get("path").and_then(Value::as_str) else {
                return false;
            };
            let path = Path::new(path);
            if path.parent() != Some(self.config.output_dir.join(id).as_path()) {
                return false;
            }
            let Ok(meta) = fs::metadata(path) else {
                return false;
            };
            if !meta.is_file()
                || meta.len() == 0
                || meta.len()
                    > if kind == "video" {
                        VIDEO_LIMIT as u64
                    } else {
                        IMAGE_LIMIT as u64
                    }
            {
                return false;
            }
            let Ok(bytes) = fs::read(path) else {
                return false;
            };
            let Some(expected) = item.get("sha256").and_then(Value::as_str) else {
                return false;
            };
            if digest(&bytes) != expected || (kind != "video" && image_type(&bytes).is_err()) {
                return false;
            }
        }
        true
    }
    pub fn run(&self, kind: &str, input: &Value, id: &str) -> Result<Value> {
        self.run_prepared(kind, input, id, None)
    }
    fn require_resolved_image_model(&self, kind: &str) -> Result<()> {
        if matches!(kind, "image" | "edit")
            && self.config.image_model == crate::models::AUTO_IMAGE_MODEL
        {
            bail!("图片模型 auto 尚未解析；请先查询模型列表并固定具体版本后再创建任务。");
        }
        Ok(())
    }
    fn run_prepared(
        &self,
        kind: &str,
        input: &Value,
        id: &str,
        prepared: Option<Vec<FilePart>>,
    ) -> Result<Value> {
        self.require_resolved_image_model(kind)?;
        validate(kind, input, &self.config.image_model)?;
        id_check(id, 100)?;
        let deadline = Instant::now() + self.config.timeout;
        let _permit = self.permit(deadline)?;
        let _lock = self.lock(&format!("job-{id}"))?;
        let file = self.config.data_dir.join("jobs").join(format!("{id}.json"));
        let expected = self.task_fingerprint(kind, input);
        let mut journal = read_json(&file)?;
        if let Some(record) = &journal
            && record["fingerprint"].as_str() != Some(&expected)
        {
            bail!("任务 ID 已用于不同参数、模型、账户或服务地址。");
        }
        if let Some(record) = journal.as_mut() {
            match record["state"].as_str() {
                Some("done") => {
                    if self.cache_valid(kind, &record["result"], id) {
                        return Ok(record["result"].clone());
                    }
                    if record.get("response").is_none() {
                        bail!("缓存文件缺失或损坏且任务记录不含下载响应，已阻止重新生成。");
                    }
                    record["state"] = json!("received");
                    save_json(&file, record)?;
                }
                Some("submitting") => {
                    let diagnostic = record["error"]
                        .as_str()
                        .map(|message| self.safe_error(&anyhow!("{message}")));
                    bail!(
                        "先前提交结果未知，已阻止重复计费；请先在媒体服务控制台核对后再决定是否创建新任务。{}",
                        diagnostic
                            .map(|message| format!(" 最近诊断：{message}"))
                            .unwrap_or_default()
                    );
                }
                Some("failed") => bail!("{}", record["error"].as_str().unwrap_or("远端任务失败。")),
                Some("received") => {}
                _ => bail!("任务状态损坏，已阻止重复提交。"),
            }
        }
        if journal.is_none() {
            let path = if kind == "image" {
                "/v1/images/generations"
            } else if kind == "edit" {
                "/v1/images/edits"
            } else {
                "/v1/videos"
            };
            let mut builder = self.client.post(format!("{}{path}", self.config.base_url));
            if kind == "image" {
                builder=builder.json(&json!({"model":self.config.image_model,"prompt":input["prompt"],"n":input.get("n").cloned().unwrap_or(json!(1)),"size":input.get("size").cloned().unwrap_or(json!("auto")),"quality":input.get("quality").cloned().unwrap_or(json!("auto")),"format":input.get("format").cloned().unwrap_or(json!("png")),"response_format":"url"}));
            } else {
                let files = match prepared {
                    Some(files) => files,
                    None => self.references(kind, input, deadline)?,
                };
                builder = builder.multipart(self.form(kind, input, files)?);
            }
            self.check(deadline)?;
            let mut record = json!({"fingerprint":expected,"kind":kind,"state":"submitting"});
            save_json(&file, &record)?;
            let response = match self.post(path, builder, deadline) {
                Ok(value) => value,
                Err(error) => {
                    if error
                        .downcast_ref::<ApiFailure>()
                        .is_some_and(|failure| failure.definitive)
                    {
                        record["state"] = json!("failed");
                    }
                    record["error"] = json!(self.safe_error(&error));
                    save_json(&file, &record)?;
                    return Err(error);
                }
            };
            record["state"] = json!("received");
            record["response"] = response;
            save_json(&file, &record)?;
            journal = Some(record);
        }
        let mut record = journal.context("任务记录丢失。")?;
        let mut response = record["response"].clone();
        if kind == "video" {
            let task_id = response
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .context("视频响应缺少任务 ID；请勿自动创建新任务重试。")?
                .to_owned();
            loop {
                self.check(deadline)?;
                let status = response
                    .get("status")
                    .or_else(|| response.pointer("/detail/status"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if [
                    "failed",
                    "error",
                    "cancelled",
                    "canceled",
                    "rejected",
                    "expired",
                ]
                .contains(&status.as_str())
                {
                    let message = "视频生成失败或已取消，请检查模型权限、参数和额度。";
                    record["state"] = json!("failed");
                    record["error"] = json!(message);
                    save_json(&file, &record)?;
                    bail!(message);
                }
                if ["completed", "succeeded", "success", "succeed"].contains(&status.as_str()) {
                    break;
                }
                if !status.is_empty()
                    && ![
                        "queued",
                        "pending",
                        "processing",
                        "running",
                        "in_progress",
                        "submitted",
                    ]
                    .contains(&status.as_str())
                {
                    bail!("服务返回未识别的视频状态，已停止等待；可使用同一 ID 恢复。");
                }
                self.wait(self.config.poll_interval, deadline)?;
                let mut url = secure_url(&self.config.base_url)?;
                url.set_path("/v1/videos/");
                url.path_segments_mut()
                    .map_err(|_| anyhow!("服务地址无效。"))?
                    .pop_if_empty()
                    .push(&task_id);
                response = self.get_api(url.path(), deadline)?;
                response["id"] = json!(task_id);
                record["response"] = response.clone();
                save_json(&file, &record)?;
            }
            record["response"] = response.clone();
            save_json(&file, &record)?;
        }
        let artifacts = self.artifacts(kind, &response, id, deadline)?;
        let mut result = json!({"status":"completed","model":if kind=="video"{input["model"].clone()}else{json!(self.config.image_model)},"artifacts":artifacts});
        if result["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item.get("path").is_some())
        {
            record["state"] = json!("done");
            record["result"] = result.clone();
            save_json(&file, &record)?;
        } else {
            result["warning"] =
                json!("生成已完成，但部分结果保存失败；使用同一 ID 恢复仅重新保存，不重新生成。");
        }
        Ok(result)
    }
    fn artifacts(
        &self,
        kind: &str,
        response: &Value,
        id: &str,
        deadline: Instant,
    ) -> Result<Vec<Value>> {
        let items = if kind == "video" {
            let url = response
                .get("video_url")
                .or_else(|| response.pointer("/detail/video_url"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    let mut url = Url::parse(&self.config.base_url).expect("validated base URL");
                    url.path_segments_mut()
                        .expect("HTTPS base")
                        .clear()
                        .push("v1")
                        .push("videos")
                        .push(response["id"].as_str().unwrap_or(""))
                        .push("content");
                    url.to_string()
                });
            vec![json!({"url":url})]
        } else {
            response
                .get("data")
                .and_then(Value::as_array)
                .cloned()
                .context("接口未返回有效媒体结果，不能将聊天文本当成图片。")?
        };
        if items.is_empty()
            || items.iter().any(|item| {
                item.get("url").and_then(Value::as_str).is_none()
                    && item.get("b64_json").and_then(Value::as_str).is_none()
            })
        {
            bail!("接口未返回有效媒体结果。");
        }
        let dir = self.config.output_dir.join(id);
        fs::create_dir_all(&dir)?;
        let mut output = Vec::new();
        for (index, item) in items.iter().enumerate() {
            self.check(deadline)?;
            let mut artifact = json!({"index":index+1});
            if let Some(url) = item.get("url") {
                artifact["url"] = url.clone();
            }
            let saved: Result<(PathBuf, String)> = (|| {
                let bytes = if let Some(encoded) = item.get("b64_json").and_then(Value::as_str) {
                    let clean: String = encoded
                        .chars()
                        .filter(|c| *c != '\n' && *c != '\r')
                        .collect();
                    let bytes = STANDARD.decode(clean).context("图片 Base64 无效。")?;
                    if bytes.len() > IMAGE_LIMIT {
                        bail!("图片超过大小限制。");
                    }
                    bytes
                } else {
                    let url = secure_url(item["url"].as_str().context("媒体 URL 无效。")?)?;
                    let base = secure_url(&self.config.base_url)?;
                    let auth = kind == "video"
                        && url.origin() == base.origin()
                        && url.path().starts_with("/v1/videos/")
                        && url.path().ends_with("/content");
                    let r = self.download(
                        url.as_str(),
                        auth,
                        deadline,
                        if kind == "video" {
                            VIDEO_LIMIT
                        } else {
                            IMAGE_LIMIT
                        },
                    )?;
                    if kind == "video"
                        && (r.body.is_empty()
                            || !r.headers.get(CONTENT_TYPE.as_str()).is_some_and(|s| {
                                s.contains("video/") || s.contains("octet-stream")
                            }))
                    {
                        bail!("视频下载内容类型无效。");
                    }
                    r.body
                };
                let extension = if kind == "video" {
                    if item["url"]
                        .as_str()
                        .and_then(|s| Url::parse(s).ok())
                        .is_some_and(|u| u.path().to_ascii_lowercase().ends_with(".webm"))
                    {
                        ".webm"
                    } else {
                        ".mp4"
                    }
                } else {
                    image_type(&bytes)?.1
                };
                self.check(deadline)?;
                let file = dir.join(format!("{}{extension}", index + 1));
                let temp = dir.join(format!("{}.tmp", Uuid::new_v4()));
                fs::write(&temp, &bytes)?;
                if let Err(error) = replace_file(&temp, &file) {
                    let _ = fs::remove_file(&temp);
                    return Err(error);
                }
                Ok((file, digest(&bytes)))
            })();
            match saved {
                Ok((file, sha)) => {
                    artifact["path"] = json!(file);
                    artifact["sha256"] = json!(sha);
                }
                Err(error) => {
                    self.check(deadline)?;
                    artifact["download_error"] = json!(self.safe_error(&error));
                }
            }
            output.push(artifact);
        }
        Ok(output)
    }
    pub fn batch(&self, kind: &str, jobs: &[Value], id: &str, concurrency: usize) -> Result<Value> {
        self.require_resolved_image_model(kind)?;
        if jobs.is_empty() || jobs.len() > 20 {
            bail!("jobs 需要 1–20 个任务。");
        }
        if !(1..=3).contains(&concurrency) {
            bail!("concurrency 必须是 1–3 的整数。");
        }
        id_check(id, 90)?;
        for input in jobs {
            validate(kind, input, &self.config.image_model)?;
        }
        let _lock = self.lock(&format!("batch-{id}"))?;
        let file = self
            .config
            .data_dir
            .join("batches")
            .join(format!("{id}.json"));
        let expected = fingerprint(
            &json!({"kind":kind,"jobs":jobs,"image_model":if kind=="video"{Value::Null}else{json!(self.config.image_model)},"endpoint":self.config.base_url,"credential":digest(self.config.api_key.as_bytes())}),
        );
        if let Some(previous) = read_json(&file)?
            && previous["fingerprint"].as_str() != Some(&expected)
        {
            bail!("批次 ID 已用于不同参数、模型、账户或服务地址。");
        }
        let deadline = Instant::now() + self.config.timeout;
        let mut prepared = Vec::new();
        // Every new reference is validated before any worker can submit a paid request.
        for (index, input) in jobs.iter().enumerate() {
            self.check(deadline)?;
            let child = read_json(
                &self
                    .config
                    .data_dir
                    .join("jobs")
                    .join(format!("{id}-{}.json", index + 1)),
            )?;
            if let Some(child) = child {
                if child["fingerprint"].as_str() != Some(&self.task_fingerprint(kind, input)) {
                    bail!("批次子任务 ID 已用于不同参数。");
                }
                prepared.push(None);
            } else {
                prepared.push(Some(self.references(kind, input, deadline)?));
            }
        }
        save_json(&file, &json!({"fingerprint":expected}))?;
        let prepared = Mutex::new(prepared);
        let results = Mutex::new(vec![None; jobs.len()]);
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..concurrency.min(jobs.len()) {
                let prepared = &prepared;
                let results = &results;
                let next = &next;
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::SeqCst);
                        if index >= jobs.len() {
                            break;
                        }
                        let files =
                            prepared.lock().unwrap_or_else(|e| e.into_inner())[index].take();
                        let result = self.run_prepared(
                            kind,
                            &jobs[index],
                            &format!("{id}-{}", index + 1),
                            files,
                        );
                        let mut value = match result {
                            Ok(value) => value,
                            Err(error) => {
                                json!({"status":"failed","error":self.safe_error(&error)})
                            }
                        };
                        value["index"] = json!(index + 1);
                        results.lock().unwrap_or_else(|e| e.into_inner())[index] = Some(value);
                    }
                });
            }
        });
        let values: Vec<Value> = results
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
            .into_iter()
            .map(|value| value.expect("worker result"))
            .collect();
        let succeeded = values.iter().filter(|v| v["status"] == "completed").count();
        Ok(
            json!({"status":if succeeded==jobs.len(){"completed"}else if succeeded>0{"partial"}else{"failed"},"succeeded":succeeded,"failed":jobs.len()-succeeded,"results":values}),
        )
    }
    fn listed_models(&self) -> Result<Vec<Value>> {
        let response = self.get_api(
            "/v1/models",
            Instant::now() + self.config.timeout.min(Duration::from_secs(15)),
        )?;
        response
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .context("模型接口响应缺少 data 数组。")
    }
    fn image_model_from_list(&self, models: &[Value]) -> Result<String> {
        if self.config.image_model == crate::models::AUTO_IMAGE_MODEL {
            crate::models::latest_image_model(models)
        } else {
            Ok(self.config.image_model.clone())
        }
    }
    pub fn resolve_image_model(&self) -> Result<String> {
        if self.config.image_model != crate::models::AUTO_IMAGE_MODEL {
            return Ok(self.config.image_model.clone());
        }
        self.image_model_from_list(&self.listed_models()?)
    }
    pub fn doctor(&self) -> Result<Value> {
        let models = self.listed_models()?;
        let resolved = self.image_model_from_list(&models)?;
        let image_model_listed = models
            .iter()
            .any(|model| model.get("id").and_then(Value::as_str) == Some(&resolved));
        let mut result = json!({
            "status":"reachable",
            "model_count":models.len(),
            "image_model":self.config.image_model,
            "resolved_image_model":resolved,
            "model_selection":if self.config.image_model == crate::models::AUTO_IMAGE_MODEL {"auto"} else {"explicit"},
            "image_model_listed":image_model_listed,
            "media_generation_verified":false
        });
        if !image_model_listed {
            result["warning"] = json!(
                "模型列表未包含当前图片模型；请核对 BMCLI_IMAGE_MODEL 或账户权限。模型列表查询成功不代表生成已验证。"
            );
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn png() -> Vec<u8> {
        STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/a9sAAAAASUVORK5CYII=").unwrap()
    }
    fn response(value: Value) -> WireResponse {
        WireResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: serde_json::to_vec(&value).unwrap(),
        }
    }
    fn fixture(
        transport: impl Fn(Request) -> Result<WireResponse> + Send + Sync + 'static,
    ) -> Service {
        let dir = std::env::temp_dir().join(format!("boring-moke-media-{}", Uuid::new_v4()));
        let config = Config {
            api_key: "TEST_SECRET".into(),
            base_url: "https://api.example.test".into(),
            image_model: "gpt-image-2".into(),
            data_dir: dir.join("data"),
            output_dir: dir.join("media"),
            timeout: Duration::from_secs(5),
            poll_interval: Duration::from_millis(1),
        };
        let mut service = Service::new(config, Arc::new(AtomicBool::new(false))).unwrap();
        service.transport = Some(Arc::new(transport));
        service
    }
    #[test]
    fn validation_prevents_invalid_paid_requests() {
        assert!(validate("unknown", &json!({"prompt":"cat"}), "m").is_err());
        for seconds in ["0", "-1", "0.5", ""] {
            assert!(
                validate(
                    "video",
                    &json!({"prompt":"move","model":"veo","seconds":seconds}),
                    "m"
                )
                .is_err()
            );
        }
        assert!(validate("image", &json!({"prompt":"cat","size":"999x999"}), "m").is_err());
    }
    #[test]
    fn image_request_cache_and_deleted_file_repair() {
        let posts = Arc::new(AtomicUsize::new(0));
        let count = posts.clone();
        let s = fixture(move |request| {
            assert_eq!(request.method(), reqwest::Method::POST);
            assert_eq!(request.url().path(), "/v1/images/generations");
            assert_eq!(request.headers()[AUTHORIZATION], "Bearer TEST_SECRET");
            count.fetch_add(1, Ordering::SeqCst);
            Ok(response(
                json!({"data":[{"b64_json":STANDARD.encode(png())}]}),
            ))
        });
        let input = json!({"prompt":"cat"});
        let a = s.run("image", &input, "cache").unwrap();
        assert_eq!(a, s.run("image", &input, "cache").unwrap());
        let file = a["artifacts"][0]["path"].as_str().unwrap();
        fs::remove_file(file).unwrap();
        assert_eq!(a, s.run("image", &input, "cache").unwrap());
        assert_eq!(posts.load(Ordering::SeqCst), 1);
        assert_eq!(fs::read(file).unwrap(), png());
        assert!(s.run("image", &json!({"prompt":"dog"}), "cache").is_err());
    }
    #[test]
    fn ambiguous_post_is_not_resent() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let s = fixture(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            bail!("socket closed")
        });
        assert!(
            s.run("image", &json!({"prompt":"cat"}), "unknown")
                .unwrap_err()
                .to_string()
                .contains("结果未知")
        );
        assert!(
            s.run("image", &json!({"prompt":"cat"}), "unknown")
                .unwrap_err()
                .to_string()
                .contains("阻止重复计费")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn model_404_preserves_safe_diagnostic_without_reposting() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let s = fixture(move |request| {
            assert_eq!(request.method(), reqwest::Method::POST);
            assert_eq!(request.url().path(), "/v1/images/generations");
            count.fetch_add(1, Ordering::SeqCst);
            let mut failure = response(json!({"error":{
                "code":"model_not_found", "type":"invalid_request_error", "param":"model",
                "message":"private prompt TEST_SECRET must never be printed"
            }}));
            failure.status = 404;
            Ok(failure)
        });
        let input = json!({"prompt":"cat"});
        let error = s
            .run("image", &input, "missing-model")
            .unwrap_err()
            .to_string();
        for expected in [
            "媒体服务 HTTP 404",
            "POST /v1/images/generations",
            "code=model_not_found",
            "type=invalid_request_error",
            "param=model",
            "bmcli ig doctor --check-api",
            "未自动重复提交",
        ] {
            assert!(error.contains(expected), "{error}");
        }
        assert!(!error.contains("private prompt"));
        assert!(!error.contains("TEST_SECRET"));
        let journal = read_json(&s.config.data_dir.join("jobs/missing-model.json"))
            .unwrap()
            .unwrap();
        assert_eq!(journal["state"], "submitting");
        assert_eq!(journal["error"], error);
        assert!(!journal.to_string().contains("TEST_SECRET"));
        let resumed = s
            .run("image", &input, "missing-model")
            .unwrap_err()
            .to_string();
        assert!(resumed.contains("阻止重复计费"));
        assert!(resumed.contains(&error));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn route_404_never_echoes_html_or_untrusted_request_paths() {
        let s = fixture(|request| {
            assert_eq!(request.url().path(), "/v1/models");
            Ok(WireResponse {
                status: 404,
                headers: BTreeMap::new(),
                body: b"<html>private body TEST_SECRET</html>".to_vec(),
            })
        });
        let error = s.doctor().unwrap_err().to_string();
        assert!(error.contains("媒体服务 HTTP 404"));
        assert!(error.contains("GET /v1/models"));
        assert!(!error.contains("private body"));
        assert!(!error.contains("TEST_SECRET"));
        assert!(!error.contains("<html>"));
        assert!(!error.contains("未自动重复提交"));
        let mut failure = response(json!({}));
        failure.status = 404;
        let error = s
            .decode(failure, "GET", "/v1/videos/private-task-id")
            .unwrap_err()
            .to_string();
        assert!(error.contains("GET /v1/videos/{id}"));
        assert!(!error.contains("private-task-id"));
    }
    #[test]
    fn server_error_identifiers_reject_malformed_or_sensitive_values() {
        let s = fixture(|_| bail!("must not call"));
        for value in [
            json!(""),
            json!("x".repeat(81)),
            json!("bad\ncode"),
            json!("bad\u{1b}[31m"),
            json!("https://example.test/secret"),
            json!("private text"),
            json!("错误"),
            json!("TEST_SECRET"),
            json!("prefix_test_secret_suffix"),
            json!("sk-another-secret"),
            json!("sk_another_secret"),
            json!("Bearer-secret"),
            Value::Null,
            json!(123),
            json!({"nested":"secret"}),
            json!(["secret"]),
        ] {
            let mut failure = response(json!({"error":{
                "code":value, "type":value, "param":value,
                "message":"private response TEST_SECRET\nraw message"
            }}));
            failure.status = 400;
            let error = s
                .decode(failure, "POST", "/v1/images/generations")
                .unwrap_err()
                .to_string();
            for rejected in [
                "code=",
                "type=",
                "param=",
                "TEST_SECRET",
                "private response",
                "raw message",
            ] {
                assert!(!error.contains(rejected), "{error}");
            }
            assert!(!error.chars().any(char::is_control));
            assert!(error.chars().count() <= 600);
        }
        assert_eq!(
            s.safe_error(&anyhow!("TEST_SECRET\n\u{1b}body")),
            "[REDACTED]body"
        );
        assert_eq!(s.safe_error(&anyhow!("TEST_\nSECRET")), "[REDACTED]");
        let escaped: Value = serde_json::from_str(
            r#"{"error":{"code":"TEST_\u0053ECRET","type":"%54%45%53%54%5f%53%45%43%52%45%54","param":"model"}}"#,
        ).unwrap();
        assert_eq!(s.server_error_fields(&escaped), "param=model");
        let boundary = "x".repeat(80);
        assert_eq!(
            s.server_error_fields(
                &json!({"error":{"code":boundary,"type":"bad value","param":"model"}})
            ),
            format!("code={boundary}, param=model")
        );
    }
    #[test]
    fn model_change_does_not_reuse_cache() {
        let mut s = fixture(|_| {
            Ok(response(
                json!({"data":[{"b64_json":STANDARD.encode(png())}]}),
            ))
        });
        s.run("image", &json!({"prompt":"cat"}), "model").unwrap();
        s.config.image_model = "another-model".into();
        assert!(s.run("image", &json!({"prompt":"cat"}), "model").is_err());
    }
    #[test]
    fn batch_preflight_missing_reference_makes_no_post() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let s = fixture(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            bail!("must not call")
        });
        let jobs = vec![
            json!({"model":"veo","prompt":"first"}),
            json!({"model":"veo","prompt":"second","input_reference":s.config.data_dir.join("missing.png")}),
        ];
        assert!(s.batch("video", &jobs, "bad-ref", 3).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
    #[test]
    fn batch_preserves_order_and_isolates_failure() {
        let s = fixture(|request| {
            let body = request.body().and_then(|b| b.as_bytes()).unwrap();
            let input: Value = serde_json::from_slice(body).unwrap();
            if input["prompt"] == "bad" {
                return Ok(WireResponse {
                    status: 401,
                    headers: BTreeMap::new(),
                    body: b"{}".to_vec(),
                });
            }
            Ok(response(
                json!({"data":[{"b64_json":STANDARD.encode(png())}]}),
            ))
        });
        let jobs = vec![
            json!({"prompt":"one"}),
            json!({"prompt":"bad"}),
            json!({"prompt":"three"}),
        ];
        let result = s.batch("image", &jobs, "ordered", 2).unwrap();
        assert_eq!(result["status"], "partial");
        assert_eq!(result["succeeded"], 2);
        assert_eq!(result["results"][1]["index"], 2);
        assert_eq!(result["results"][1]["status"], "failed");
    }
    #[test]
    fn cancelled_wait_keeps_video_id_and_resume_does_not_post() {
        let posts = Arc::new(AtomicUsize::new(0));
        let count = posts.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let mut s = fixture(move |request| {
            if request.method() == reqwest::Method::POST {
                count.fetch_add(1, Ordering::SeqCst);
                return Ok(response(json!({"id":"resume:1","status":"queued"})));
            }
            flag.store(true, Ordering::SeqCst);
            Ok(response(json!({"status":"processing"})))
        });
        s.cancel = cancel.clone();
        let input = json!({"prompt":"move","model":"veo"});
        assert!(s.run("video", &input, "resume").is_err());
        cancel.store(false, Ordering::SeqCst);
        s.transport = Some(Arc::new(|request| {
            assert_ne!(request.method(), reqwest::Method::POST);
            if request.url().path().ends_with("/content") {
                let mut headers = BTreeMap::new();
                headers.insert("content-type".into(), "video/mp4".into());
                Ok(WireResponse {
                    status: 200,
                    headers,
                    body: b"video-content".to_vec(),
                })
            } else {
                assert!(
                    request.url().path().ends_with("resume:1")
                        || request.url().path().ends_with("resume%3A1")
                );
                Ok(response(json!({"status":"completed"})))
            }
        }));
        assert_eq!(
            s.run("video", &input, "resume").unwrap()["status"],
            "completed"
        );
        assert_eq!(posts.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn redirect_download_never_forwards_authentication() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let s = fixture(move |request| {
            let n = count.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                assert!(request.headers().contains_key(AUTHORIZATION));
                let mut headers = BTreeMap::new();
                headers.insert(
                    "location".into(),
                    "https://cdn.example.test/video.mp4".into(),
                );
                Ok(WireResponse {
                    status: 302,
                    headers,
                    body: vec![],
                })
            } else {
                assert!(!request.headers().contains_key(AUTHORIZATION));
                Ok(WireResponse {
                    status: 200,
                    headers: BTreeMap::new(),
                    body: vec![1],
                })
            }
        });
        s.download(
            "https://api.example.test/v1/videos/id/content",
            true,
            Instant::now() + Duration::from_secs(2),
            100,
        )
        .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn production_url_validation_rejects_insecure_and_credentials() {
        for url in [
            "http://localhost/media",
            "https://user:secret@example.test/a",
            "file:///a",
        ] {
            assert!(secure_url(url).is_err());
        }
    }
    #[test]
    fn corrupt_cached_file_is_repaired_without_a_post() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let s = fixture(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(response(
                json!({"data":[{"b64_json":STANDARD.encode(png())}]}),
            ))
        });
        let input = json!({"prompt":"repair"});
        let a = s.run("image", &input, "corrupt").unwrap();
        let file = a["artifacts"][0]["path"].as_str().unwrap();
        let mut bytes = png();
        let end = bytes.len() - 1;
        bytes[end] ^= 1;
        fs::write(file, bytes).unwrap();
        s.run("image", &input, "corrupt").unwrap();
        assert_eq!(fs::read(file).unwrap(), png());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn download_failure_retries_only_download() {
        for status in [404, 503] {
            let posts = Arc::new(AtomicUsize::new(0));
            let gets = Arc::new(AtomicUsize::new(0));
            let p = posts.clone();
            let g = gets.clone();
            let s = fixture(move |request| {
                if request.method() == reqwest::Method::POST {
                    p.fetch_add(1, Ordering::SeqCst);
                    return Ok(response(
                        json!({"data":[{"url":"https://cdn.example.test/image.png"}]}),
                    ));
                }
                let count = g.fetch_add(1, Ordering::SeqCst);
                Ok(WireResponse {
                    status: if count == 0 { status } else { 200 },
                    headers: BTreeMap::new(),
                    body: png(),
                })
            });
            let input = json!({"prompt":"cat"});
            let result = s.run("image", &input, "download").unwrap();
            assert!(
                result["artifacts"][0]["download_error"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("媒体下载失败（HTTP {status}）"))
            );
            assert!(
                s.run("image", &input, "download").unwrap()["artifacts"][0]["path"].is_string()
            );
            assert_eq!(posts.load(Ordering::SeqCst), 1);
            assert_eq!(gets.load(Ordering::SeqCst), 2);
        }
    }
    #[test]
    fn auth_rejection_is_definitive_and_not_reposted() {
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let s = fixture(move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(WireResponse {
                status: 401,
                headers: BTreeMap::new(),
                body: b"{}".to_vec(),
            })
        });
        let input = json!({"prompt":"cat"});
        assert!(s.run("image", &input, "auth").is_err());
        let record = read_json(&s.config.data_dir.join("jobs/auth.json"))
            .unwrap()
            .unwrap();
        assert_eq!(record["state"], "failed");
        assert!(s.run("image", &input, "auth").is_err());
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn retained_fs2_lock_file_is_safe_after_unlock() {
        let s = fixture(|_| bail!("must not call"));
        let a = s.lock("test-lock").unwrap();
        assert!(s.lock("test-lock").is_err());
        drop(a);
        assert!(s.lock("test-lock").is_ok());
        assert!(s.config.data_dir.join("locks/test-lock.lock").exists());
    }
    #[test]
    fn edit_validates_png_mask_before_submission() {
        let s = fixture(|_| bail!("must not call"));
        fs::create_dir_all(&s.config.data_dir).unwrap();
        let image = s.config.data_dir.join("image.png");
        let mask = s.config.data_dir.join("mask.png");
        fs::write(&image, png()).unwrap();
        let mut bytes = png();
        bytes[19] = 2;
        fs::write(&mask, bytes).unwrap();
        let error = s
            .run(
                "edit",
                &json!({"prompt":"edit","images":[image],"mask":mask}),
                "bad-mask",
            )
            .unwrap_err();
        assert!(error.to_string().contains("尺寸必须一致"));
        assert!(!s.config.data_dir.join("jobs/bad-mask.json").exists());
    }
    #[test]
    fn doctor_only_returns_a_shareable_summary() {
        let s = fixture(|request| {
            assert_eq!(request.method(), reqwest::Method::GET);
            assert_eq!(request.url().path(), "/v1/models");
            Ok(response(json!({"data":[{"id":"some-private-model"}]})))
        });
        let value = s.doctor().unwrap();
        assert_eq!(
            value,
            json!({"status":"reachable","model_count":1,"image_model":"gpt-image-2",
                "resolved_image_model":"gpt-image-2","model_selection":"explicit",
                "image_model_listed":false,"media_generation_verified":false,
                "warning":"模型列表未包含当前图片模型；请核对 BMCLI_IMAGE_MODEL 或账户权限。模型列表查询成功不代表生成已验证。"})
        );
        assert!(!value.to_string().contains("private"));
    }
    #[test]
    fn doctor_reports_matching_model_without_claiming_verified_generation() {
        let s = fixture(|_| Ok(response(json!({"data":[{"id":"gpt-image-2"}]}))));
        let result = s.doctor().unwrap();
        assert_eq!(result["image_model"], "gpt-image-2");
        assert_eq!(result["image_model_listed"], true);
        assert_eq!(result["media_generation_verified"], false);
        assert!(result.get("warning").is_none());
    }
    #[test]
    fn auto_image_resolution_fetches_models_once_and_uses_the_shared_latest_policy() {
        let models = vec![
            json!({"id":"gpt-image-2","created":10}),
            json!({"id":"gpt-image-10-preview","created":50}),
            json!({"id":"gpt-image-10","created":50}),
            json!({"id":"gpt-image-10-fast","created":60}),
            json!({"id":"gpt-4.99","created":9999}),
        ];
        let expected = crate::models::latest_image_model(&models).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let mut service = fixture(move |request| {
            assert_eq!(request.method(), reqwest::Method::GET);
            assert_eq!(request.url().path(), "/v1/models");
            assert_eq!(request.headers()[AUTHORIZATION], "Bearer TEST_SECRET");
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(response(json!({"data":models})))
        });
        service.config.image_model = crate::models::AUTO_IMAGE_MODEL.into();
        assert_eq!(service.resolve_image_model().unwrap(), expected);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(service.config.image_model, crate::models::AUTO_IMAGE_MODEL);
        assert!(!service.config.data_dir.exists());
    }
    #[test]
    fn explicit_image_resolution_preserves_the_configured_id_without_any_get() {
        let mut service = fixture(|_| bail!("explicit selection must not contact the provider"));
        service.config.image_model = "provider-custom-image-v42".into();
        assert_eq!(
            service.resolve_image_model().unwrap(),
            "provider-custom-image-v42"
        );
        assert!(!service.config.data_dir.exists());
    }
    #[test]
    fn auto_resolution_without_gpt_image_candidates_stops_before_any_submission() {
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let mut service = fixture(move |request| {
            assert_eq!(request.method(), reqwest::Method::GET);
            assert_eq!(request.url().path(), "/v1/models");
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(response(
                json!({"data":[{"id":"gpt-4.1"},{"id":"dall-e-3"}]}),
            ))
        });
        service.config.image_model = crate::models::AUTO_IMAGE_MODEL.into();
        assert!(service.resolve_image_model().is_err());
        assert!(
            service
                .run("image", &json!({"prompt":"cat"}), "no-candidate")
                .is_err()
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(!service.config.data_dir.exists());
    }
    #[test]
    fn auto_resolution_requires_a_models_data_array() {
        for body in [json!({}), json!({"data":null}), json!({"data":{}})] {
            let mut service = fixture(move |request| {
                assert_eq!(request.method(), reqwest::Method::GET);
                Ok(response(body.clone()))
            });
            service.config.image_model = crate::models::AUTO_IMAGE_MODEL.into();
            assert!(
                service
                    .resolve_image_model()
                    .unwrap_err()
                    .to_string()
                    .contains("data")
            );
            assert!(!service.config.data_dir.exists());
        }
    }
    #[test]
    fn doctor_auto_reuses_one_model_list_and_reports_the_concrete_selection() {
        let models = vec![
            json!({"id":"gpt-image-2"}),
            json!({"id":"gpt-image-3.2-preview","created":80}),
        ];
        let expected = crate::models::latest_image_model(&models).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let mut service = fixture(move |request| {
            assert_eq!(request.method(), reqwest::Method::GET);
            assert_eq!(request.url().path(), "/v1/models");
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(response(json!({"data":models})))
        });
        service.config.image_model = crate::models::AUTO_IMAGE_MODEL.into();
        let result = service.doctor().unwrap();
        assert_eq!(result["image_model"], crate::models::AUTO_IMAGE_MODEL);
        assert_eq!(result["resolved_image_model"], expected);
        assert_eq!(result["model_selection"], "auto");
        assert_eq!(result["image_model_listed"], true);
        assert_eq!(result["media_generation_verified"], false);
        assert_eq!(result["model_count"], 2);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(result.get("warning").is_none());
    }
    #[test]
    fn unresolved_auto_rejects_image_edit_and_batch_before_disk_or_http_side_effects() {
        let mut service = fixture(|_| bail!("unresolved auto must never contact the provider"));
        service.config.image_model = crate::models::AUTO_IMAGE_MODEL.into();
        let jobs = [
            ("image", json!({"prompt":"cat"})),
            (
                "edit",
                json!({"prompt":"blue","images":[service.config.data_dir.join("missing.png")]}),
            ),
        ];
        for (kind, input) in jobs {
            assert!(
                service
                    .run(kind, &input, "unresolved-auto")
                    .unwrap_err()
                    .to_string()
                    .contains("auto")
            );
            assert!(
                service
                    .batch(kind, &[input], "unresolved-auto-batch", 1)
                    .unwrap_err()
                    .to_string()
                    .contains("auto")
            );
        }
        assert!(!service.config.data_dir.exists());
        assert!(!service.config.output_dir.exists());
    }

    #[test]
    fn multipart_edit_contains_model_multiple_images_and_png_mask() {
        let s = fixture(|mut request| {
            assert_eq!(request.method(), reqwest::Method::POST);
            assert_eq!(request.url().path(), "/v1/images/edits");
            assert!(
                request.headers()[CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with("multipart/form-data; boundary=")
            );
            let bytes = request.body_mut().as_mut().unwrap().buffer()?.to_vec();
            let body = String::from_utf8_lossy(&bytes);
            assert!(body.contains("name=\"model\"\r\n\r\ngpt-image-2"));
            assert_eq!(body.matches("name=\"image[]\"").count(), 2);
            assert!(body.contains("name=\"mask\""));
            assert!(body.contains("Content-Type: image/png"));
            Ok(response(
                json!({"data":[{"b64_json":STANDARD.encode(png())}]}),
            ))
        });
        fs::create_dir_all(&s.config.data_dir).unwrap();
        let image = s.config.data_dir.join("input.png");
        fs::write(&image, png()).unwrap();
        let result = s
            .run(
                "edit",
                &json!({"prompt":"blue","images":[image,image],"mask":image}),
                "multipart",
            )
            .unwrap();
        assert_eq!(result["status"], "completed");
    }

    #[test]
    fn get_temporary_failure_retries_without_a_post() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let count = attempts.clone();
        let s = fixture(move |request| {
            assert_eq!(request.method(), reqwest::Method::GET);
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                return Ok(WireResponse {
                    status: 503,
                    headers: BTreeMap::new(),
                    body: b"{}".to_vec(),
                });
            }
            Ok(response(json!({"data":[]})))
        });
        assert_eq!(s.doctor().unwrap()["model_count"], 0);
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn video_multipart_reference_and_authenticated_content_download() {
        let s = fixture(|mut request| {
            if request.method() == reqwest::Method::POST {
                assert_eq!(request.url().path(), "/v1/videos");
                let bytes = request.body_mut().as_mut().unwrap().buffer()?.to_vec();
                let body = String::from_utf8_lossy(&bytes);
                assert!(body.contains("name=\"seconds\"\r\n\r\n8"));
                assert!(body.contains("name=\"input_reference\""));
                return Ok(response(json!({"id":"video:1","status":"completed"})));
            }
            assert!(request.url().path().ends_with("/content"));
            assert_eq!(request.headers()[AUTHORIZATION], "Bearer TEST_SECRET");
            let mut headers = BTreeMap::new();
            headers.insert("content-type".into(), "video/mp4".into());
            Ok(WireResponse {
                status: 200,
                headers,
                body: b"test-video-bytes".to_vec(),
            })
        });
        fs::create_dir_all(&s.config.data_dir).unwrap();
        let reference = s.config.data_dir.join("reference.png");
        fs::write(&reference, png()).unwrap();
        let result = s
            .run(
                "video",
                &json!({"prompt":"move","model":"veo","seconds":"8","input_reference":reference}),
                "video-form",
            )
            .unwrap();
        assert_eq!(result["status"], "completed");
    }

    #[test]
    fn simultaneous_jobs_share_global_concurrency_limit() {
        let active = Arc::new(AtomicUsize::new(0));
        let maximum = Arc::new(AtomicUsize::new(0));
        let a = active.clone();
        let m = maximum.clone();
        let s = fixture(move |_| {
            let current = a.fetch_add(1, Ordering::SeqCst) + 1;
            m.fetch_max(current, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(15));
            a.fetch_sub(1, Ordering::SeqCst);
            Ok(response(
                json!({"data":[{"b64_json":STANDARD.encode(png())}]}),
            ))
        });
        std::thread::scope(|scope| {
            let service = &s;
            scope.spawn(move || {
                let jobs = (0..6)
                    .map(|i| json!({"prompt":format!("scene{i}")}))
                    .collect::<Vec<_>>();
                assert_eq!(
                    service.batch("image", &jobs, "limit", 3).unwrap()["status"],
                    "completed"
                );
            });
            assert_eq!(
                s.run("image", &json!({"prompt":"parallel"}), "separate")
                    .unwrap()["status"],
                "completed"
            );
        });
        assert!(maximum.load(Ordering::SeqCst) > 1);
        assert!(maximum.load(Ordering::SeqCst) <= 3);
    }

    #[test]
    fn process_lock_child_probe() {
        let Some(path) = std::env::var_os("BMCLI_MEDIA_LOCK_PROBE") else {
            return;
        };
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        assert!(
            file.try_lock_exclusive().is_err(),
            "parent's fs2 lock must block a different process"
        );
    }

    #[test]
    fn fs2_lock_blocks_another_process_without_a_stale_pid_file() {
        let s = fixture(|_| bail!("must not access API"));
        let guard = s.lock("cross-process").unwrap();
        let path = s.config.data_dir.join("locks/cross-process.lock");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "media::tests::process_lock_child_probe",
                "--nocapture",
            ])
            .env("BMCLI_MEDIA_LOCK_PROBE", &path);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            child.creation_flags(0x08000000);
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        drop(guard);
        assert!(s.lock("cross-process").is_ok());
    }
}
