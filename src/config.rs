use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

pub const DEFAULT_BASE_URL: &str = "https://api.ccimz.com";
pub const DEFAULT_TEMPLATE: &str = "BMCLI_API_KEY=\nBMCLI_BASE_URL=https://api.ccimz.com\nBMCLI_IMAGE_MODEL=gpt-image-2-c\nBMCLI_DATA_DIR=./.bmcli-data\n";
const DEFAULT_MODEL: &str = "gpt-image-2-c";
const DEFAULT_DATA_DIR: &str = ".bmcli-data";
const MAX_DOTENV_BYTES: u64 = 64 * 1024;
const KEYS: [&str; 4] = [
    "BMCLI_API_KEY",
    "BMCLI_BASE_URL",
    "BMCLI_IMAGE_MODEL",
    "BMCLI_DATA_DIR",
];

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
fn env_path(cwd: &Path, env_file: Option<&Path>) -> PathBuf {
    absolute(cwd, env_file.unwrap_or_else(|| Path::new(".env")))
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
fn model_name(value: &str) -> Result<String> {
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
fn parse_dotenv(text: &str) -> Result<BTreeMap<String, String>> {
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
        if !KEYS.contains(&key) {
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

pub fn inspect(cwd: &Path, env_file: Option<&Path>) -> Result<Settings> {
    let path = env_path(cwd, env_file);
    let values = match fs::metadata(&path) {
        Ok(meta) => {
            if !meta.is_file() || meta.len() > MAX_DOTENV_BYTES {
                bail!(".env 必须是最大64KB的本地文本文件。");
            }
            let text = fs::read_to_string(&path)
                .context("无法读取 UTF-8 .env 文件，请检查文件权限与编码。")?;
            parse_dotenv(&text)?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && env_file.is_none() => BTreeMap::new(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!(
            "指定的 .env 文件不存在：{}。可运行 bmcli ig config init --env-file PATH 创建空密钥模板。",
            path.display()
        ),
        Err(_) => bail!("无法读取指定的 .env 文件，请检查路径与权限。"),
    };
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
    let data_dir = absolute(parent, get("BMCLI_DATA_DIR").unwrap_or(DEFAULT_DATA_DIR));
    let key_source = if api_key.is_empty() {
        "missing"
    } else {
        "dotenv"
    }
    .to_owned();
    Ok(Settings {
        env_file: path,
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
                "尚未配置 API Key。请在所选 .env 文件中填写 BMCLI_API_KEY；不要把密钥作为命令参数或发送到聊天中。"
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
        json!({"status":"ok","runtime":"rust","env_file":self.env_file,
            "base_url":self.base_url,"image_model":self.image_model,"data_dir":self.data_dir,
            "key_source":self.key_source,"key_configured":!self.api_key.is_empty()})
    }
}

pub fn configure(
    cwd: &Path,
    env_file: Option<&Path>,
    base_url: Option<&str>,
    image_model: Option<&str>,
) -> Result<()> {
    let target = env_path(cwd, env_file);
    let url = normalize_base_url(base_url.unwrap_or(DEFAULT_BASE_URL))?;
    let model = model_name(image_model.unwrap_or(DEFAULT_MODEL))?;
    let text = if url == DEFAULT_BASE_URL && model == DEFAULT_MODEL {
        DEFAULT_TEMPLATE.to_owned()
    } else {
        format!(
            "BMCLI_API_KEY=\nBMCLI_BASE_URL={url}\nBMCLI_IMAGE_MODEL={model}\nBMCLI_DATA_DIR=./.bmcli-data\n"
        )
    };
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
    fn fixture(text: &str) -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".env"), text).unwrap();
        dir
    }
    #[test]
    fn missing_default_file_has_nonsecret_defaults_without_creating_files() {
        let dir = tempfile::tempdir().unwrap();
        let s = inspect(dir.path(), None).unwrap();
        assert_eq!(s.env_file, dir.path().join(".env"));
        assert_eq!(s.base_url, DEFAULT_BASE_URL);
        assert_eq!(s.image_model, DEFAULT_MODEL);
        assert_eq!(s.data_dir, dir.path().join(".bmcli-data"));
        assert_eq!(s.key_source, "missing");
        assert!(s.api_key().is_err());
        assert_eq!(s.public_json()["key_configured"], false);
        assert!(!dir.path().join(".env").exists());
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
        let s = inspect(dir.path(), None).unwrap();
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
        let s = inspect(dir.path(), None).unwrap();
        assert_eq!(s.api_key().unwrap(), "$UNEXPANDED_KEY");
        assert_eq!(s.data_dir, dir.path().join("${UNEXPANDED_DIR}/data"));
    }
    #[test]
    fn bom_crlf_quotes_comments_and_spaces_are_supported() {
        let dir = fixture(
            "\u{feff} # comment\r\n\r\n BMCLI_API_KEY = 'DUMMY#KEY' # comment\r\nBMCLI_BASE_URL = \"https://api.example.test/v1\"\r\nBMCLI_IMAGE_MODEL = gpt-image-2-c  # comment\r\nBMCLI_DATA_DIR = 'folder with spaces'\r\n",
        );
        let s = inspect(dir.path(), None).unwrap();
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
            let e = inspect(d.path(), None).err().unwrap().to_string();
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
            assert!(inspect(d.path(), None).is_err());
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
        let s = inspect(d.path(), None).unwrap();
        assert_eq!(s.key_source, "missing");
        assert_eq!(s.redact("useful failure"), "useful failure");
        assert_eq!(s.base_url, DEFAULT_BASE_URL);
    }
    #[test]
    fn init_creates_an_empty_key_template_and_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        configure(d.path(), None, None, None).unwrap();
        let f = d.path().join(".env");
        assert_eq!(fs::read_to_string(&f).unwrap(), DEFAULT_TEMPLATE);
        fs::write(&f, "BMCLI_API_KEY=DUMMY_KEEP_EXISTING\n").unwrap();
        assert!(configure(d.path(), None, None, None).is_err());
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
        assert!(inspect(d.path(), None).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn created_template_is_private_to_the_current_user() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        configure(d.path(), None, None, None).unwrap();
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
