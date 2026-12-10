use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
#[cfg(test)]
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

pub const DEFAULT_BASE_URL: &str = "https://api.ccimz.com";
pub const DEFAULT_TEMPLATE: &str = "BMCLI_API_KEY=\nBMCLI_BASE_URL=https://api.ccimz.com\nBMCLI_IMAGE_MODEL=auto\nBMCLI_DATA_DIR=\n";
const DEFAULT_MODEL: &str = crate::models::AUTO_IMAGE_MODEL;
const DEFAULT_DATA_DIR: &str = ".bmcli-data";
const MAX_DOTENV_BYTES: u64 = 64 * 1024;
pub const MAX_API_KEY_BYTES: usize = 4096;
const KEYS: [&str; 4] = [
    "BMCLI_API_KEY",
    "BMCLI_BASE_URL",
    "BMCLI_IMAGE_MODEL",
    "BMCLI_DATA_DIR",
];
const OPERATION_KEYS: [&str; 3] = ["BMCLI_API_KEY", "BMCLI_BASE_URL", "BMCLI_IMAGE_MODEL"];

#[derive(Clone)]
pub struct Config {
    pub api_key: String,
    pub base_url: String,
    pub image_model: String,
    pub data_dir: PathBuf,
    pub output_dir: PathBuf,
    pub timeout: Duration,
    pub poll_interval: Duration,
}

/// Settings are read only from the selected local .env file.
pub struct Settings {
    pub env_file: PathBuf,
    pub env_files: Vec<PathBuf>,
    pub base_url: String,
    pub image_model: String,
    pub data_dir: PathBuf,
    pub key_source: String,
    api_key: String,
}

fn absolute(base: &Path, path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    if path.is_absolute() {
        path.to_owned()
    } else {
        base.join(path)
    }
}
#[cfg(test)]
fn default_env_path_with(
    platform: &str,
    getenv: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf> {
    Ok(crate::paths::app_home_with(platform, getenv)?.join("env/image-generator/.env"))
}

pub fn env_path(cwd: &Path, env_file: Option<&Path>) -> Result<PathBuf> {
    if let Some(file) = env_file {
        let path = absolute(cwd, file);
        if !path.is_absolute() {
            bail!(".env 必须解析为绝对路径，请使用 --env-file PATH 指定。");
        }
        Ok(path)
    } else {
        Ok(crate::paths::discover(cwd)?.feature_env_file())
    }
}

pub fn normalize_base_url(value: &str) -> Result<String> {
    let url = Url::parse(value).map_err(|_| anyhow!("API URL 无效。"))?;
    let authority = value
        .split_once("://")
        .map(|(_, tail)| tail.split(['/', '?', '#']).next().unwrap_or(""));
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || authority.is_some_and(|s| s.contains('@'))
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/" | "/v1" | "/v1/")
        || url.host_str().is_none()
    {
        bail!("API URL 必须为 HTTPS 根地址或以 /v1 结尾，不得包含账号、查询参数或片段。");
    }
    Ok(url.origin().ascii_serialization())
}
pub(crate) fn model_name(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        bail!("图片模型名称必须为1–128位字母、数字、点、下划线或连字符。");
    }
    Ok(value.to_owned())
}

fn quoted_value(raw: &str, quote: char) -> Result<String> {
    let mut value = String::new();
    let mut chars = raw.char_indices();
    chars.next();
    while let Some((index, ch)) = chars.next() {
        if ch == quote {
            let tail = raw[index + ch.len_utf8()..].trim_start();
            if !tail.is_empty() && !tail.starts_with('#') {
                bail!("引号后仅允许空白或注释。");
            }
            return Ok(value);
        }
        if quote == '"' && ch == '\\' {
            let Some((_, escaped)) = chars.next() else {
                bail!("引号中的转义未完成。");
            };
            match escaped {
                '"' => value.push('"'),
                '\\' => value.push('\\'),
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                '0' => value.push('\0'),
                other => {
                    value.push('\\');
                    value.push(other);
                }
            }
        } else {
            value.push(ch);
        }
    }
    bail!("配置值的引号未闭合；不支持多行值。");
}
fn literal_value(raw: &str) -> Result<String> {
    let raw = raw.trim();
    if let Some(quote @ ('\'' | '"')) = raw.chars().next() {
        return quoted_value(raw, quote);
    }
    let mut previous_space = true;
    for (index, ch) in raw.char_indices() {
        if ch == '#' && previous_space {
            return Ok(raw[..index].trim_end().to_owned());
        }
        previous_space = ch.is_whitespace();
    }
    Ok(raw.to_owned())
}
#[cfg(test)]
fn parse_dotenv(text: &str) -> Result<BTreeMap<String, String>> {
    parse_dotenv_keys(text, &KEYS)
}
pub(crate) fn parse_dotenv_keys(text: &str, allowed: &[&str]) -> Result<BTreeMap<String, String>> {
    let mut values = BTreeMap::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, raw) = line
            .split_once('=')
            .ok_or_else(|| anyhow!(".env 第{}行需要 KEY=VALUE。", index + 1))?;
        let key = key.trim();
        if !allowed.contains(&key) {
            bail!(".env 第{}行包含不支持的配置键。", index + 1);
        }
        if values.contains_key(key) {
            bail!(".env 配置键重复：{key}。");
        }
        let value = literal_value(raw)
            .map_err(|_| anyhow!(".env 第{}行的配置值无效，请检查引号和注释。", index + 1))?;
        if value.chars().any(char::is_control) {
            bail!(".env 第{}行不允许换行或其他控制字符。", index + 1);
        }
        values.insert(key.to_owned(), value);
    }
    Ok(values)
}

fn read_values(
    path: &Path,
    allowed: &[&str],
    required: bool,
) -> Result<Option<BTreeMap<String, String>>> {
    match fs::metadata(path) {
        Ok(meta) => {
            if !meta.is_file() || meta.len() > MAX_DOTENV_BYTES {
                bail!(".env 必须是最大64KB的本地文本文件。");
            }
            let text = fs::read_to_string(path)
                .context("无法读取 UTF-8 .env 文件，请检查文件权限与编码。")?;
            Ok(Some(parse_dotenv_keys(&text, allowed)?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!(
            "指定的 .env 文件不存在：{}。可运行 bmcli ig config init --env-file PATH 创建空密钥模板。",
            path.display()
        ),
        Err(_) => bail!("无法读取指定的 .env 文件，请检查路径与权限。"),
    }
}
pub fn inspect(cwd: &Path, env_file: Option<&Path>) -> Result<Settings> {
    inspect_for_operation(cwd, env_file, None)
}
pub fn inspect_for_operation(
    cwd: &Path,
    env_file: Option<&Path>,
    operation: Option<&str>,
) -> Result<Settings> {
    if let Some(file) = env_file {
        let path = env_path(cwd, Some(file))?;
        let values = read_values(&path, &KEYS, true)?.unwrap_or_default();
        let parent = path.parent().context(".env 路径无效。")?;
        return settings(
            path.clone(),
            vec![path.clone()],
            values,
            parent.join(DEFAULT_DATA_DIR),
        );
    }
    inspect_layout(&crate::paths::discover(cwd)?, operation)
}
pub(crate) fn inspect_layout(
    layout: &crate::paths::Layout,
    operation: Option<&str>,
) -> Result<Settings> {
    let path = layout.feature_env_file();
    let mut files = Vec::new();
    let mut values = BTreeMap::new();
    if let Some(primary) = read_values(&path, &KEYS, false)? {
        values = primary;
        files.push(path.clone());
    }
    if let Some(operation) = operation {
        if !crate::paths::OPERATIONS.contains(&operation) {
            bail!("未知的二级功能配置名称。");
        }
        let secondary = layout
            .env_root
            .join("image-generator")
            .join(operation)
            .join(".env");
        if let Some(overrides) = read_values(&secondary, &OPERATION_KEYS, false)? {
            values.extend(overrides);
            files.push(secondary);
        }
    }
    settings(path, files, values, layout.feature_data_dir())
}
fn settings(
    path: PathBuf,
    env_files: Vec<PathBuf>,
    values: BTreeMap<String, String>,
    default_data: PathBuf,
) -> Result<Settings> {
    let get = |key: &str| {
        values
            .get(key)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
    };
    let api_key = get("BMCLI_API_KEY").unwrap_or("").to_owned();
    let base_url = normalize_base_url(get("BMCLI_BASE_URL").unwrap_or(DEFAULT_BASE_URL))?;
    let image_model = model_name(get("BMCLI_IMAGE_MODEL").unwrap_or(DEFAULT_MODEL))?;
    let parent = path.parent().ok_or_else(|| anyhow!(".env 路径无效。"))?;
    let data_value = values
        .get("BMCLI_DATA_DIR")
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty());
    let data_dir = data_value
        .map(|value| absolute(parent, value))
        .unwrap_or(default_data);
    let key_source = if api_key.is_empty() {
        "missing"
    } else {
        "dotenv"
    }
    .to_owned();
    Ok(Settings {
        env_file: path,
        env_files,
        base_url,
        image_model,
        data_dir,
        key_source,
        api_key,
    })
}
impl Settings {
    pub fn api_key(&self) -> Result<String> {
        if self.api_key.is_empty() {
            bail!(
                "尚未配置 API Key。请运行 bmcli ig config set-key，或用 --env-file PATH 选择文件后设置 BMCLI_API_KEY；不要把密钥作为命令参数或发送到聊天中。"
            );
        }
        Ok(self.api_key.clone())
    }
    pub fn redact(&self, message: &str) -> String {
        if self.api_key.is_empty() {
            message.to_owned()
        } else {
            message.replace(&self.api_key, "[REDACTED]")
        }
    }
    pub fn public_json(&self) -> Value {
        json!({"status":"ok","runtime":"rust","env_file":self.env_file,"env_files":self.env_files,
            "base_url":self.base_url,"image_model":self.image_model,"data_dir":self.data_dir,
            "key_source":self.key_source,"key_configured":!self.api_key.is_empty()})
    }
}

fn read_editable_env(path: &Path) -> Result<Option<String>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => bail!("无法检查 .env 文件，请检查路径与权限。"),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        bail!(".env 必须是普通文件，不能是符号链接或目录。");
    }
    if metadata.permissions().readonly() {
        bail!(".env 为只读文件，未修改密钥。");
    }
    if metadata.len() > MAX_DOTENV_BYTES {
        bail!(".env 文件超过64KB，未修改密钥。");
    }
    let text = fs::read_to_string(path)
        .map_err(|_| anyhow!("无法读取 UTF-8 .env 文件，请检查权限与编码。"))?;
    if text.len() as u64 > MAX_DOTENV_BYTES {
        bail!(".env 文件超过64KB，未修改密钥。");
    }
    Ok(Some(text))
}

fn validate_editable_values(values: &BTreeMap<String, String>) -> Result<()> {
    let configured = |name: &str| {
        values
            .get(name)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
    };
    normalize_base_url(configured("BMCLI_BASE_URL").unwrap_or(DEFAULT_BASE_URL))?;
    model_name(configured("BMCLI_IMAGE_MODEL").unwrap_or(DEFAULT_MODEL))?;
    Ok(())
}

/// Return the original trailing whitespace/comment, after an already validated value.
fn value_suffix(raw: &str) -> &str {
    let trimmed = raw.trim_start();
    if let Some(quote @ ('\'' | '"')) = trimmed.chars().next() {
        let mut chars = trimmed.char_indices();
        chars.next();
        while let Some((index, character)) = chars.next() {
            if quote == '"' && character == '\\' {
                chars.next();
            } else if character == quote {
                return &trimmed[index + character.len_utf8()..];
            }
        }
    } else {
        let mut previous_space = true;
        for (index, character) in raw.char_indices() {
            if character == '#' && previous_space {
                let comment_start = raw[..index].trim_end().len();
                return &raw[comment_start..];
            }
            previous_space = character.is_whitespace();
        }
    }
    &raw[raw.trim_end().len()..]
}

fn dotenv_literal(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn with_updated_key(text: &str, key: &str) -> String {
    let encoded = dotenv_literal(key);
    let mut updated = String::with_capacity(text.len() + encoded.len());
    let mut replaced = false;
    for line in text.split_inclusive('\n') {
        let (body, newline) = if let Some(body) = line.strip_suffix("\r\n") {
            (body, "\r\n")
        } else if let Some(body) = line.strip_suffix('\n') {
            (body, "\n")
        } else {
            (line, "")
        };
        if let Some((left, raw)) = body
            .split_once('=')
            .filter(|(left, _)| left.trim_start_matches('\u{feff}').trim() == "BMCLI_API_KEY")
        {
            updated.push_str(left);
            updated.push('=');
            updated.push_str(&encoded);
            updated.push_str(value_suffix(raw));
            updated.push_str(newline);
            replaced = true;
            continue;
        }
        updated.push_str(line);
    }
    if !replaced {
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push_str(newline);
        }
        updated.push_str("BMCLI_API_KEY=");
        updated.push_str(&encoded);
        updated.push_str(newline);
    }
    updated
}

/// Save one credential in the selected local .env, without exposing it in errors.
pub fn set_key(cwd: &Path, env_file: Option<&Path>, key: &str) -> Result<PathBuf> {
    set_key_with_template(cwd, env_file, key, DEFAULT_TEMPLATE, &KEYS)
}

pub fn set_key_for_operation(cwd: &Path, operation: &str, key: &str) -> Result<PathBuf> {
    if !crate::paths::OPERATIONS.contains(&operation) {
        bail!("未知的二级功能配置名称。");
    }
    let layout = crate::paths::discover(cwd)?;
    set_operation_key_in_layout(cwd, &layout, operation, key)
}

fn set_operation_key_in_layout(
    cwd: &Path,
    layout: &crate::paths::Layout,
    operation: &str,
    key: &str,
) -> Result<PathBuf> {
    if !crate::paths::OPERATIONS.contains(&operation) {
        bail!("未知的二级功能配置名称。");
    }
    let target = layout
        .env_root
        .join("image-generator")
        .join(operation)
        .join(".env");
    set_key_with_template(cwd, Some(&target), key, "BMCLI_API_KEY=\n", &OPERATION_KEYS)
}

fn set_key_with_template(
    cwd: &Path,
    env_file: Option<&Path>,
    key: &str,
    template: &str,
    allowed_keys: &[&str],
) -> Result<PathBuf> {
    if key.is_empty()
        || key.len() > MAX_API_KEY_BYTES
        || key
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        bail!("API Key 必须为1–4096字节，且不含空白或控制字符。");
    }
    let target = env_path(cwd, env_file)?;
    let parent = target.parent().ok_or_else(|| anyhow!(".env 路径无效。"))?;
    fs::create_dir_all(parent).map_err(|_| anyhow!("无法创建 .env 所在目录。"))?;
    let original = read_editable_env(&target)?;
    let text = original.as_deref().unwrap_or(template);
    let values = parse_dotenv_keys(text, allowed_keys)?;
    validate_editable_values(&values)?;
    let updated = with_updated_key(text, key);
    if updated.len() as u64 > MAX_DOTENV_BYTES {
        bail!("更新后 .env 将超过64KB，未修改密钥。");
    }
    let parsed = parse_dotenv_keys(&updated, allowed_keys)?;
    if parsed.get("BMCLI_API_KEY").map(String::as_str) != Some(key) {
        bail!("无法安全编码 API Key，未修改文件。");
    }
    let mut temporary = tempfile::Builder::new()
        .prefix(".env.bmcli-tmp-")
        .tempfile_in(parent)
        .map_err(|_| anyhow!("无法创建同目录配置临时文件，未修改密钥。"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|_| anyhow!("无法设置私有配置文件权限，未修改密钥。"))?;
    }
    temporary
        .write_all(updated.as_bytes())
        .and_then(|_| temporary.as_file().sync_all())
        .map_err(|_| anyhow!("无法写入配置临时文件，原 .env 未修改。"))?;
    if read_editable_env(&target)? != original {
        bail!(".env 在更新期间已改变，未覆盖，请重试。");
    }
    if original.is_some() {
        temporary
            .persist(&target)
            .map_err(|_| anyhow!("无法原子替换 .env，原文件未修改。"))?;
    } else {
        temporary
            .persist_noclobber(&target)
            .map_err(|_| anyhow!("无法创建 .env，目标可能已存在，请重试。"))?;
    }
    Ok(target)
}

pub fn configure(
    cwd: &Path,
    env_file: Option<&Path>,
    base_url: Option<&str>,
    image_model: Option<&str>,
) -> Result<()> {
    configure_with_data(cwd, env_file, base_url, image_model, None)
}

pub fn configure_with_data(
    cwd: &Path,
    env_file: Option<&Path>,
    base_url: Option<&str>,
    image_model: Option<&str>,
    data_dir: Option<&Path>,
) -> Result<()> {
    let target = env_path(cwd, env_file)?;
    let url = normalize_base_url(base_url.unwrap_or(DEFAULT_BASE_URL))?;
    let model = model_name(image_model.unwrap_or(DEFAULT_MODEL))?;
    let data_literal = if let Some(path) = data_dir {
        let value = path
            .to_str()
            .ok_or_else(|| anyhow!("数据目录必须是有效的 UTF-8 路径。"))?;
        if value.trim().is_empty() || value.chars().any(char::is_control) {
            bail!("数据目录不能为空或包含控制字符。");
        }
        dotenv_literal(value)
    } else {
        String::new()
    };
    let text = if url == DEFAULT_BASE_URL && model == DEFAULT_MODEL && data_dir.is_none() {
        DEFAULT_TEMPLATE.to_owned()
    } else {
        format!(
            "BMCLI_API_KEY=\nBMCLI_BASE_URL={url}\nBMCLI_IMAGE_MODEL={model}\nBMCLI_DATA_DIR={data_literal}\n"
        )
    };
    if text.len() as u64 > MAX_DOTENV_BYTES {
        bail!("配置模板超过64KB，未创建 .env 文件。");
    }
    let parent = target.parent().ok_or_else(|| anyhow!(".env 路径无效。"))?;
    fs::create_dir_all(parent).context("无法创建 .env 所在目录。")?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = match options.open(&target) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => bail!(
            ".env 已存在，未覆盖：{}。请直接编辑该文件。",
            target.display()
        ),
        Err(_) => bail!("无法创建 .env 文件，请检查目录权限。"),
    };
    if file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = fs::remove_file(&target);
        bail!("无法写入 .env 模板。");
    }
    eprintln!(
        "已创建空密钥模板：{}。请填写 BMCLI_API_KEY。",
        target.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    #[test]
    fn feature_and_operation_layers_share_global_data_and_list_their_sources() {
        let d = tempfile::tempdir().unwrap();
        let layout = crate::paths::discover_at(&d.path().join(".env")).unwrap();
        fs::create_dir_all(layout.feature_env_file().parent().unwrap()).unwrap();
        fs::write(layout.feature_env_file(),"BMCLI_API_KEY=PRIMARY_DUMMY\nBMCLI_BASE_URL=https://primary.example.test\nBMCLI_IMAGE_MODEL=primary-model\nBMCLI_DATA_DIR=\n").unwrap();
        let secondary = layout.env_root.join("image-generator/generate/.env");
        fs::create_dir_all(secondary.parent().unwrap()).unwrap();
        fs::write(&secondary,"BMCLI_API_KEY=SECONDARY_DUMMY\nBMCLI_BASE_URL=https://secondary.example.test\nBMCLI_IMAGE_MODEL=secondary-model\n").unwrap();
        let settings = inspect_layout(&layout, Some("generate")).unwrap();
        assert_eq!(settings.api_key().unwrap(), "SECONDARY_DUMMY");
        assert_eq!(settings.base_url, "https://secondary.example.test");
        assert_eq!(settings.image_model, "secondary-model");
        assert_eq!(settings.data_dir, layout.feature_data_dir());
        assert_eq!(settings.env_file, layout.feature_env_file());
        assert_eq!(
            settings.env_files,
            vec![layout.feature_env_file(), secondary]
        );
        assert!(!settings.public_json().to_string().contains("DUMMY"));
        assert_eq!(
            inspect_layout(&layout, Some("edit"))
                .unwrap()
                .api_key()
                .unwrap(),
            "PRIMARY_DUMMY"
        );
    }
    #[test]
    fn setting_an_operation_key_creates_only_that_override_and_inherits_the_primary_settings() {
        let d = tempfile::tempdir().unwrap();
        let layout = crate::paths::discover_at(&d.path().join(".env")).unwrap();
        fs::create_dir_all(layout.feature_env_file().parent().unwrap()).unwrap();
        let primary = "BMCLI_API_KEY=PRIMARY_DUMMY\nBMCLI_BASE_URL=https://primary.example.test\nBMCLI_IMAGE_MODEL=primary-model\nBMCLI_DATA_DIR=\n";
        fs::write(layout.feature_env_file(), primary).unwrap();
        let saved =
            set_operation_key_in_layout(d.path(), &layout, "generate", "SECONDARY_DUMMY").unwrap();
        assert_eq!(saved, layout.env_root.join("image-generator/generate/.env"));
        assert_eq!(
            fs::read_to_string(&saved).unwrap(),
            "BMCLI_API_KEY=\"SECONDARY_DUMMY\"\n"
        );
        assert_eq!(
            fs::read_to_string(layout.feature_env_file()).unwrap(),
            primary
        );
        let settings = inspect_layout(&layout, Some("generate")).unwrap();
        assert_eq!(settings.api_key().unwrap(), "SECONDARY_DUMMY");
        assert_eq!(settings.base_url, "https://primary.example.test");
        assert_eq!(settings.image_model, "primary-model");
        assert_eq!(settings.data_dir, layout.feature_data_dir());
    }
    #[test]
    fn updating_an_operation_key_preserves_url_model_and_comments() {
        let d = tempfile::tempdir().unwrap();
        let layout = crate::paths::discover_at(&d.path().join(".env")).unwrap();
        let target = layout.env_root.join("image-generator/edit/.env");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        let original = "# operation settings\nBMCLI_API_KEY='OLD_DUMMY' # retain\nBMCLI_BASE_URL=https://secondary.example.test\nBMCLI_IMAGE_MODEL=secondary-model\n";
        fs::write(&target, original).unwrap();
        let key = "NEW#DUMMY$\"literal\\value";
        set_operation_key_in_layout(d.path(), &layout, "edit", key).unwrap();
        let after = fs::read_to_string(&target).unwrap();
        assert!(after.starts_with("# operation settings\n"));
        assert!(after.contains(" # retain\n"));
        assert!(after.ends_with(
            "BMCLI_BASE_URL=https://secondary.example.test\nBMCLI_IMAGE_MODEL=secondary-model\n"
        ));
        let settings = inspect_layout(&layout, Some("edit")).unwrap();
        assert_eq!(settings.api_key().unwrap(), key);
        assert_eq!(settings.base_url, "https://secondary.example.test");
        assert_eq!(settings.image_model, "secondary-model");
        assert!(!settings.public_json().to_string().contains(key));
    }
    #[test]
    fn operation_key_setting_rejects_unknown_operations_and_forbidden_data_without_overwriting() {
        let d = tempfile::tempdir().unwrap();
        let layout = crate::paths::discover_at(&d.path().join(".env")).unwrap();
        assert!(set_key_for_operation(d.path(), "../escape", "NEW_DUMMY").is_err());
        assert!(set_operation_key_in_layout(d.path(), &layout, "unknown", "NEW_DUMMY").is_err());
        assert!(!layout.env_root.exists());
        let target = layout.env_root.join("image-generator/video/.env");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        let original = "BMCLI_API_KEY=OLD_DUMMY\nBMCLI_DATA_DIR=\n";
        fs::write(&target, original).unwrap();
        let error = set_operation_key_in_layout(d.path(), &layout, "video", "NEW_PRIVATE_DUMMY")
            .unwrap_err();
        assert!(!error.to_string().contains("NEW_PRIVATE_DUMMY"));
        assert_eq!(fs::read_to_string(&target).unwrap(), original);
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
    }
    #[test]
    fn explicit_empty_operation_key_disables_inheritance_and_data_override_is_forbidden() {
        let d = tempfile::tempdir().unwrap();
        let layout = crate::paths::discover_at(&d.path().join(".env")).unwrap();
        let file = layout.env_root.join("image-generator/edit/.env");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(layout.feature_env_file(), "BMCLI_API_KEY=PRIMARY_DUMMY\n").unwrap();
        fs::write(&file, "BMCLI_API_KEY=\n").unwrap();
        assert!(
            inspect_layout(&layout, Some("edit"))
                .unwrap()
                .api_key()
                .is_err()
        );
        fs::write(&file, "BMCLI_DATA_DIR=\n").unwrap();
        assert!(inspect_layout(&layout, Some("edit")).is_err());
        assert!(inspect_layout(&layout, Some("../escape")).is_err());
    }
    #[test]
    fn explicit_file_is_single_source_even_with_a_matching_operation_folder() {
        let d = fixture("BMCLI_API_KEY=SELECTED_DUMMY\nBMCLI_DATA_DIR=\n");
        fs::create_dir_all(d.path().join("generate")).unwrap();
        fs::write(
            d.path().join("generate/.env"),
            "BMCLI_API_KEY=DO_NOT_LOAD\n",
        )
        .unwrap();
        let s = inspect_for_operation(d.path(), Some(Path::new(".env")), Some("generate")).unwrap();
        assert_eq!(s.api_key().unwrap(), "SELECTED_DUMMY");
        assert_eq!(s.env_files, vec![d.path().join(".env")]);
        assert_eq!(s.data_dir, d.path().join(".bmcli-data"));
    }
    #[test]
    fn a_feature_data_override_is_resolved_beside_the_feature_file() {
        let d = tempfile::tempdir().unwrap();
        let layout = crate::paths::discover_at(&d.path().join(".env")).unwrap();
        fs::create_dir_all(layout.feature_env_file().parent().unwrap()).unwrap();
        fs::write(layout.feature_env_file(), "BMCLI_DATA_DIR=custom-data\n").unwrap();
        assert_eq!(
            inspect_layout(&layout, Some("batch")).unwrap().data_dir,
            layout.env_root.join("image-generator/custom-data")
        );
    }
    fn fixture(text: &str) -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".env"), text).unwrap();
        dir
    }
    #[test]
    fn default_files_live_in_the_platform_user_configuration_directory() {
        let dir = tempfile::tempdir().unwrap();
        let variables = BTreeMap::from([
            ("APPDATA", dir.path().join("appdata").into_os_string()),
            ("HOME", dir.path().join("home").into_os_string()),
            ("XDG_CONFIG_HOME", dir.path().join("xdg").into_os_string()),
        ]);
        for (platform, root) in [
            ("windows", dir.path().join("appdata")),
            ("macos", dir.path().join("home/Library/Application Support")),
            ("linux", dir.path().join("xdg")),
        ] {
            assert_eq!(
                default_env_path_with(platform, |name| variables.get(name).cloned()).unwrap(),
                root.join("boring-moke-cli/env/image-generator/.env")
            );
        }
        assert_eq!(
            default_env_path_with("linux", |name| {
                (name == "HOME").then(|| dir.path().join("home").into_os_string())
            })
            .unwrap(),
            dir.path()
                .join("home/.config/boring-moke-cli/env/image-generator/.env")
        );
        assert!(!dir.path().join(".env").exists());
    }
    #[test]
    fn missing_or_relative_user_configuration_locations_require_an_explicit_file() {
        for platform in ["windows", "macos", "linux", "unsupported"] {
            let error = default_env_path_with(platform, |_| None)
                .unwrap_err()
                .to_string();
            assert!(error.contains("配置目录"));
            assert!(default_env_path_with(platform, |_| Some("relative/path".into())).is_err());
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            env_path(dir.path(), Some(Path::new(".env"))).unwrap(),
            dir.path().join(".env")
        );
    }
    #[test]
    fn explicitly_missing_file_fails_with_setup_guidance() {
        let dir = tempfile::tempdir().unwrap();
        let e = inspect(dir.path(), Some(Path::new("elsewhere.env")))
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("不存在"));
        assert!(e.contains("config init"));
    }
    #[test]
    fn file_values_are_loaded_and_public_output_is_redacted() {
        let dir = fixture(
            "BMCLI_API_KEY=  DUMMY_SECRET_ONLY_FOR_TEST  \nBMCLI_BASE_URL=https://api.example.test/v1/\nBMCLI_IMAGE_MODEL=custom-model\nBMCLI_DATA_DIR=files\n",
        );
        let s = inspect(dir.path(), Some(Path::new(".env"))).unwrap();
        assert_eq!(s.api_key().unwrap(), "DUMMY_SECRET_ONLY_FOR_TEST");
        assert_eq!(s.base_url, "https://api.example.test");
        assert_eq!(s.image_model, "custom-model");
        assert_eq!(s.data_dir, dir.path().join("files"));
        assert_eq!(s.key_source, "dotenv");
        assert!(!s.public_json().to_string().contains("DUMMY_SECRET"));
        assert_eq!(
            s.redact("failure DUMMY_SECRET_ONLY_FOR_TEST"),
            "failure [REDACTED]"
        );
    }
    #[test]
    fn values_are_literal_and_not_expanded() {
        let dir =
            fixture("BMCLI_API_KEY='$UNEXPANDED_KEY'\nBMCLI_DATA_DIR=\"${UNEXPANDED_DIR}/data\"\n");
        let s = inspect(dir.path(), Some(Path::new(".env"))).unwrap();
        assert_eq!(s.api_key().unwrap(), "$UNEXPANDED_KEY");
        assert_eq!(s.data_dir, dir.path().join("${UNEXPANDED_DIR}/data"));
    }
    #[test]
    fn bom_crlf_quotes_comments_and_spaces_are_supported() {
        let dir = fixture(
            "\u{feff} # comment\r\n\r\n BMCLI_API_KEY = 'DUMMY#KEY' # comment\r\nBMCLI_BASE_URL = \"https://api.example.test/v1\"\r\nBMCLI_IMAGE_MODEL = gpt-image-2  # comment\r\nBMCLI_DATA_DIR = 'folder with spaces'\r\n",
        );
        let s = inspect(dir.path(), Some(Path::new(".env"))).unwrap();
        assert_eq!(s.api_key().unwrap(), "DUMMY#KEY");
        assert_eq!(s.base_url, "https://api.example.test");
        assert_eq!(s.data_dir, dir.path().join("folder with spaces"));
    }
    #[test]
    fn malformed_duplicate_and_unknown_keys_fail_without_echoing_values() {
        for text in [
            "BMCLI_API_KEY=DUMMY_PRIVATE\nBMCLI_API_KEY=another\n",
            "OTHER_SETTING=DUMMY_PRIVATE\n",
            "BMCLI_API_KEY=\"DUMMY_PRIVATE\n",
            "export BMCLI_API_KEY=DUMMY_PRIVATE\n",
            "BMCLI_API_KEY='DUMMY_PRIVATE' trailing\n",
            "DUMMY_PRIVATE",
        ] {
            let d = fixture(text);
            let e = inspect(d.path(), Some(Path::new(".env")))
                .err()
                .unwrap()
                .to_string();
            assert!(!e.contains("DUMMY_PRIVATE"));
        }
    }
    #[test]
    fn multiline_and_control_characters_are_rejected() {
        for text in [
            "BMCLI_API_KEY=\"first\\nsecond\"\n",
            "BMCLI_API_KEY=\"first\\rsecond\"\n",
            "BMCLI_API_KEY=\"first\\0second\"\n",
            "BMCLI_API_KEY='first\nsecond'\n",
            "BMCLI_API_KEY=first\0second\n",
        ] {
            let d = fixture(text);
            assert!(inspect(d.path(), Some(Path::new(".env"))).is_err());
        }
    }
    #[test]
    fn selected_file_controls_the_relative_data_directory() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("project/configuration");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("chosen.env"), "BMCLI_DATA_DIR=task-data\n").unwrap();
        let s = inspect(
            d.path(),
            Some(Path::new("project/configuration/chosen.env")),
        )
        .unwrap();
        assert_eq!(s.env_file, base.join("chosen.env"));
        assert_eq!(s.data_dir, base.join("task-data"));
    }
    #[test]
    fn empty_key_and_whitespace_preserve_missing_state() {
        let d = fixture(
            "BMCLI_API_KEY=\"   \"\nBMCLI_BASE_URL=\nBMCLI_IMAGE_MODEL=\nBMCLI_DATA_DIR=\n",
        );
        let s = inspect(d.path(), Some(Path::new(".env"))).unwrap();
        assert_eq!(s.key_source, "missing");
        assert_eq!(s.redact("useful failure"), "useful failure");
        assert_eq!(s.base_url, DEFAULT_BASE_URL);
    }
    #[test]
    fn init_creates_an_empty_key_template_and_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        configure(d.path(), Some(Path::new(".env")), None, None).unwrap();
        let f = d.path().join(".env");
        assert_eq!(fs::read_to_string(&f).unwrap(), DEFAULT_TEMPLATE);
        fs::write(&f, "BMCLI_API_KEY=DUMMY_KEEP_EXISTING\n").unwrap();
        assert!(configure(d.path(), Some(Path::new(".env")), None, None).is_err());
        assert_eq!(
            fs::read_to_string(f).unwrap(),
            "BMCLI_API_KEY=DUMMY_KEEP_EXISTING\n"
        );
    }
    #[test]
    fn init_supports_a_selected_path_and_validated_nonsecret_overrides() {
        let d = tempfile::tempdir().unwrap();
        let p = Path::new("nested/selected.env");
        configure(
            d.path(),
            Some(p),
            Some("https://api.example.test/v1/"),
            Some("custom-model"),
        )
        .unwrap();
        let s = inspect(d.path(), Some(p)).unwrap();
        assert_eq!(s.base_url, "https://api.example.test");
        assert_eq!(s.image_model, "custom-model");
        assert_eq!(s.key_source, "missing");
        assert!(
            configure(
                d.path(),
                Some(Path::new("bad.env")),
                Some("http://example.test"),
                None
            )
            .is_err()
        );
        assert!(!d.path().join("bad.env").exists());
    }
    #[test]
    fn init_custom_data_preserves_spaces_hash_quotes_backslashes_and_dollar_literals() {
        for value in [
            "data folder/#$'\"\\literal",
            " folder with edge spaces ",
            "${UNEXPANDED_DATA}/files",
        ] {
            let d = tempfile::tempdir().unwrap();
            let selected = Path::new("selected.env");
            configure_with_data(d.path(), Some(selected), None, None, Some(Path::new(value)))
                .unwrap();
            let text = fs::read_to_string(d.path().join(selected)).unwrap();
            let parsed = parse_dotenv(&text).unwrap();
            assert_eq!(parsed.len(), 4);
            assert_eq!(parsed["BMCLI_DATA_DIR"], value);
            let settings = inspect(d.path(), Some(selected)).unwrap();
            assert_eq!(settings.key_source, "missing");
            assert_eq!(settings.data_dir, d.path().join(value));
            assert!(!settings.data_dir.exists());
        }
    }
    #[test]
    fn init_custom_relative_data_is_based_on_the_selected_env_parent() {
        let d = tempfile::tempdir().unwrap();
        let selected = Path::new("configuration/selected.env");
        configure_with_data(
            d.path(),
            Some(selected),
            None,
            None,
            Some(Path::new("relative-data")),
        )
        .unwrap();
        let settings = inspect(d.path(), Some(selected)).unwrap();
        assert_eq!(
            settings.data_dir,
            d.path().join("configuration/relative-data")
        );
        assert!(!settings.data_dir.exists());
        assert!(!d.path().join("relative-data").exists());
    }
    #[test]
    fn init_custom_absolute_data_is_unchanged_and_existing_configuration_is_never_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let selected = Path::new("configuration/selected.env");
        let data = d.path().join("absolute data");
        configure_with_data(d.path(), Some(selected), None, None, Some(&data)).unwrap();
        assert_eq!(inspect(d.path(), Some(selected)).unwrap().data_dir, data);
        assert!(!data.exists());
        let path = d.path().join(selected);
        let original = fs::read(&path).unwrap();
        assert!(
            configure_with_data(
                d.path(),
                Some(selected),
                None,
                None,
                Some(Path::new("replacement"))
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    #[test]
    fn init_rejects_empty_control_and_oversized_data_values_before_creating_files() {
        let oversized = "x".repeat(MAX_DOTENV_BYTES as usize);
        for value in [
            "",
            "   ",
            "line\nvalue",
            "tab\tvalue",
            "nul\0value",
            oversized.as_str(),
        ] {
            let d = tempfile::tempdir().unwrap();
            assert!(
                configure_with_data(
                    d.path(),
                    Some(Path::new("configuration/selected.env")),
                    None,
                    None,
                    Some(Path::new(value))
                )
                .is_err()
            );
            assert!(!d.path().join("configuration").exists());
        }
    }
    #[cfg(unix)]
    #[test]
    fn init_rejects_non_utf8_data_paths_before_creating_files() {
        use std::os::unix::ffi::OsStringExt;
        let d = tempfile::tempdir().unwrap();
        let data = PathBuf::from(OsString::from_vec(vec![0xff]));
        assert!(
            configure_with_data(
                d.path(),
                Some(Path::new("selected.env")),
                None,
                None,
                Some(&data)
            )
            .is_err()
        );
        assert!(!d.path().join("selected.env").exists());
    }
    #[test]
    fn endpoints_and_models_are_strictly_validated() {
        for suffix in ["", "/", "/v1", "/v1/"] {
            assert_eq!(
                normalize_base_url(&format!("https://api.example.test{suffix}")).unwrap(),
                "https://api.example.test"
            );
        }
        for value in [
            "http://api.example.test",
            "https://a:b@api.example.test",
            "https://@api.example.test",
            "https://api.example.test?key=x",
            "https://api.example.test#frag",
            "https://api.example.test/api",
            "not a url",
        ] {
            assert!(normalize_base_url(value).is_err());
        }
        let d = fixture("BMCLI_IMAGE_MODEL=model with spaces\n");
        assert!(inspect(d.path(), Some(Path::new(".env"))).is_err());
    }
    #[test]
    fn set_key_creates_a_selected_template_and_leaves_no_backup_or_lock_file() {
        let d = tempfile::tempdir().unwrap();
        let selected = Path::new("nested/selected.env");
        let saved = set_key(d.path(), Some(selected), "NEW_DUMMY_KEY").unwrap();
        assert_eq!(saved, d.path().join(selected));
        let settings = inspect(d.path(), Some(selected)).unwrap();
        assert_eq!(settings.api_key().unwrap(), "NEW_DUMMY_KEY");
        assert_eq!(settings.base_url, DEFAULT_BASE_URL);
        assert_eq!(settings.image_model, DEFAULT_MODEL);
        assert!(!settings.public_json().to_string().contains("NEW_DUMMY_KEY"));
        assert_eq!(fs::read_dir(saved.parent().unwrap()).unwrap().count(), 1);
    }
    #[test]
    fn set_key_changes_only_the_key_value_and_preserves_bom_crlf_and_comments() {
        let original = "\u{feff}# project comment\r\n BMCLI_API_KEY = 'OLD_DUMMY'  # key comment\r\nBMCLI_BASE_URL = https://api.example.test/v1 # endpoint comment\r\nBMCLI_IMAGE_MODEL = custom-model\r\nBMCLI_DATA_DIR = 'folder with spaces'\r\n# final comment\r\n";
        let d = fixture(original);
        set_key(d.path(), Some(Path::new(".env")), "NEW_DUMMY").unwrap();
        assert_eq!(
            fs::read_to_string(d.path().join(".env")).unwrap(),
            original.replace("= 'OLD_DUMMY'", "=\"NEW_DUMMY\"")
        );
        let settings = inspect(d.path(), Some(Path::new(".env"))).unwrap();
        assert_eq!(settings.api_key().unwrap(), "NEW_DUMMY");
        assert_eq!(settings.image_model, "custom-model");
        assert_eq!(settings.data_dir, d.path().join("folder with spaces"));
    }
    #[test]
    fn set_key_appends_a_missing_entry_without_rewriting_other_lines() {
        let original = "# header\nBMCLI_BASE_URL=https://api.example.test\nBMCLI_DATA_DIR='existing folder' # keep";
        let d = fixture(original);
        set_key(d.path(), Some(Path::new(".env")), "APPENDED_DUMMY").unwrap();
        assert_eq!(
            fs::read_to_string(d.path().join(".env")).unwrap(),
            format!("{original}\nBMCLI_API_KEY=\"APPENDED_DUMMY\"\n")
        );
    }
    #[test]
    fn set_key_preserves_special_characters_as_literals_without_expansion() {
        let d = fixture(DEFAULT_TEMPLATE);
        for key in [
            "abc#def",
            "a'b\"c\\d$KEY${ENV}#value",
            r"literal\n\r\t\0",
            "井号#引号\"反斜线\\$变量",
        ] {
            set_key(d.path(), Some(Path::new(".env")), key).unwrap();
            assert_eq!(
                inspect(d.path(), Some(Path::new(".env")))
                    .unwrap()
                    .api_key()
                    .unwrap(),
                key
            );
        }
    }
    #[test]
    fn set_key_rejects_invalid_input_without_touching_existing_or_missing_files() {
        let original = "# retain\nBMCLI_API_KEY=OLD_DUMMY\n";
        let d = fixture(original);
        let oversized = "X".repeat(MAX_API_KEY_BYTES + 1);
        let oversized_utf8 = "界".repeat(MAX_API_KEY_BYTES / 3 + 1);
        for key in [
            "",
            " ",
            " leading",
            "trailing ",
            "has space",
            "line\nvalue",
            "tab\tvalue",
            "nul\0value",
            oversized.as_str(),
            oversized_utf8.as_str(),
        ] {
            let error = set_key(d.path(), Some(Path::new(".env")), key)
                .unwrap_err()
                .to_string();
            if !key.trim().is_empty() {
                assert!(!error.contains(key));
            }
            assert_eq!(fs::read_to_string(d.path().join(".env")).unwrap(), original);
            assert!(set_key(d.path(), Some(Path::new("missing/selected.env")), key).is_err());
        }
        assert!(!d.path().join("missing").exists());
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }
    #[test]
    fn set_key_accepts_the_documented_maximum_byte_length() {
        let d = fixture(DEFAULT_TEMPLATE);
        let key = "X".repeat(MAX_API_KEY_BYTES);
        set_key(d.path(), Some(Path::new(".env")), &key).unwrap();
        assert_eq!(
            inspect(d.path(), Some(Path::new(".env")))
                .unwrap()
                .api_key()
                .unwrap(),
            key
        );
    }
    #[test]
    fn set_key_preserves_invalid_original_configuration_and_never_echoes_credentials() {
        for original in [
            "BMCLI_API_KEY=OLD_DUMMY\nBMCLI_API_KEY=duplicate\n",
            "OTHER_SETTING=OLD_DUMMY\n",
            "BMCLI_API_KEY='OLD_DUMMY\n",
            "BMCLI_BASE_URL=http://invalid.example.test\n",
            "BMCLI_IMAGE_MODEL=invalid model\n",
        ] {
            let d = fixture(original);
            let error = set_key(d.path(), Some(Path::new(".env")), "NEW_PRIVATE_DUMMY")
                .unwrap_err()
                .to_string();
            assert!(!error.contains("NEW_PRIVATE_DUMMY"));
            assert!(!error.contains("OLD_DUMMY"));
            assert_eq!(fs::read_to_string(d.path().join(".env")).unwrap(), original);
            assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
        }
    }
    #[test]
    fn set_key_cannot_replace_directories_or_readonly_files() {
        let d = fixture("BMCLI_API_KEY=OLD_DUMMY\n");
        let path = d.path().join(".env");
        let permissions = fs::metadata(&path).unwrap().permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        let result = set_key(d.path(), Some(Path::new(".env")), "NEW_DUMMY");
        fs::set_permissions(&path, permissions).unwrap();
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "BMCLI_API_KEY=OLD_DUMMY\n"
        );
        fs::create_dir(d.path().join("directory.env")).unwrap();
        assert!(set_key(d.path(), Some(Path::new("directory.env")), "NEW_DUMMY").is_err());
        assert!(d.path().join("directory.env").is_dir());
    }
    #[test]
    fn set_key_rejects_invalid_utf8_and_oversized_output_without_corrupting_the_original() {
        let d = fixture("BMCLI_API_KEY=OLD_DUMMY\n");
        let path = d.path().join(".env");
        fs::write(&path, [0xff, 0xfe, 0xfd]).unwrap();
        assert!(set_key(d.path(), Some(Path::new(".env")), "NEW_DUMMY").is_err());
        assert_eq!(fs::read(&path).unwrap(), [0xff, 0xfe, 0xfd]);
        let original = format!(
            "#{}\nBMCLI_API_KEY=x\n",
            "a".repeat(MAX_DOTENV_BYTES as usize - 40)
        );
        fs::write(&path, &original).unwrap();
        assert!(
            set_key(
                d.path(),
                Some(Path::new(".env")),
                &"X".repeat(MAX_API_KEY_BYTES)
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
    #[cfg(unix)]
    #[test]
    fn set_key_rejects_symlinks_and_preserves_the_link_destination() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let destination = d.path().join("real.env");
        fs::write(&destination, "BMCLI_API_KEY=OLD_DUMMY\n").unwrap();
        symlink(&destination, d.path().join(".env")).unwrap();
        assert!(set_key(d.path(), Some(Path::new(".env")), "NEW_DUMMY").is_err());
        assert_eq!(
            fs::read_to_string(&destination).unwrap(),
            "BMCLI_API_KEY=OLD_DUMMY\n"
        );
        assert!(
            fs::symlink_metadata(d.path().join(".env"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
    #[cfg(unix)]
    #[test]
    fn set_key_creates_and_replaces_files_with_private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join(".env");
        set_key(d.path(), Some(Path::new(".env")), "FIRST_DUMMY").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        set_key(d.path(), Some(Path::new(".env")), "SECOND_DUMMY").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    #[cfg(unix)]
    #[test]
    fn created_template_is_private_to_the_current_user() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        configure(d.path(), Some(Path::new(".env")), None, None).unwrap();
        assert_eq!(
            fs::metadata(d.path().join(".env"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}
