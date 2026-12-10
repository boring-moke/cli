//! Global env/data roots and public identity-provider settings, persisted in one .env.
use anyhow::{Context, Result, anyhow, bail};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const DEFAULT_LOGTO_ENDPOINT: &str = "https://oss.mokeaigc.ai";
pub const DEFAULT_LOGTO_CLIENT_ID: &str = "999laljqgfahhh7wi1sns";
pub const DEFAULT_LOGTO_RESOURCE: &str = "https://www.mokeaigc.ai/mcp https://www.mokeaigc.com/mcp";
pub const OPERATIONS: [&str; 5] = ["generate", "edit", "batch", "video", "video-batch"];
const GLOBAL_KEYS: [&str; 5] = [
    "BMCLI_ENV_ROOT",
    "BMCLI_DATA_ROOT",
    "BMCLI_LOGTO_ENDPOINT",
    "BMCLI_LOGTO_CLIENT_ID",
    "BMCLI_LOGTO_RESOURCE",
];

#[derive(Clone, Debug)]
pub struct Layout {
    pub bootstrap_file: PathBuf,
    pub env_root: PathBuf,
    pub data_root: PathBuf,
    pub logto_endpoint: String,
    pub logto_client_id: String,
    pub logto_resource: String,
}
impl Layout {
    pub fn feature_env_file(&self) -> PathBuf {
        self.env_root.join("image-generator/.env")
    }
    pub fn feature_data_dir(&self) -> PathBuf {
        self.data_root.join("image-generator")
    }
}
pub(crate) fn app_home_with(
    platform: &str,
    getenv: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf> {
    let value = |key: &str| getenv(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    let root = match platform {
        "windows" => value("APPDATA"),
        "macos" => value("HOME").map(|home| home.join("Library/Application Support")),
        "linux" => {
            value("XDG_CONFIG_HOME").or_else(|| value("HOME").map(|home| home.join(".config")))
        }
        _ => None,
    }
    .filter(|p| p.is_absolute())
    .ok_or_else(|| anyhow!("无法确定当前用户配置目录的绝对路径。"))?;
    Ok(root.join("boring-moke-cli"))
}
fn bootstrap_path() -> Result<PathBuf> {
    Ok(app_home_with(std::env::consts::OS, |key| std::env::var_os(key))?.join(".env"))
}
fn absolute(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_owned()
    } else {
        base.join(path)
    }
}
fn path_value(base: &Path, value: &str) -> Result<PathBuf> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        bail!("全局目录不能为空或包含控制字符。");
    }
    Ok(absolute(base, Path::new(value)))
}
pub(crate) fn discover_at(bootstrap_file: &Path) -> Result<Layout> {
    let parent = bootstrap_file.parent().context("全局 .env 路径无效。")?;
    let values = match fs::metadata(bootstrap_file) {
        Ok(metadata) => {
            if !metadata.is_file() || metadata.len() > 64 * 1024 {
                bail!("全局 .env 必须是最大64KB的普通文件。");
            }
            let text = fs::read_to_string(bootstrap_file).context("无法读取全局 UTF-8 .env。")?;
            crate::config::parse_dotenv_keys(&text, &GLOBAL_KEYS)?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(_) => bail!("无法读取全局 .env，请检查权限。"),
    };
    let literal = |key: &str, fallback: &str| {
        values
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
            .unwrap_or(fallback)
            .to_owned()
    };
    Ok(Layout {
        bootstrap_file: bootstrap_file.to_owned(),
        env_root: path_value(parent, &literal("BMCLI_ENV_ROOT", "env"))?,
        data_root: path_value(parent, &literal("BMCLI_DATA_ROOT", "data"))?,
        logto_endpoint: literal("BMCLI_LOGTO_ENDPOINT", DEFAULT_LOGTO_ENDPOINT)
            .trim()
            .trim_end_matches('/')
            .to_owned(),
        logto_client_id: literal("BMCLI_LOGTO_CLIENT_ID", DEFAULT_LOGTO_CLIENT_ID)
            .trim()
            .to_owned(),
        logto_resource: literal("BMCLI_LOGTO_RESOURCE", DEFAULT_LOGTO_RESOURCE)
            .trim()
            .to_owned(),
    })
}
pub fn discover(_cwd: &Path) -> Result<Layout> {
    discover_at(&bootstrap_path()?)
}
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}
pub(crate) fn configure_at(
    bootstrap_file: &Path,
    env_root: &Path,
    data_root: &Path,
) -> Result<Layout> {
    let parent = bootstrap_file.parent().context("全局 .env 路径无效。")?;
    let env = env_root.to_str().context("env 根目录必须为 UTF-8 路径。")?;
    let data = data_root
        .to_str()
        .context("data 根目录必须为 UTF-8 路径。")?;
    path_value(parent, env)?;
    path_value(parent, data)?;
    let template = format!(
        "BMCLI_ENV_ROOT={}\nBMCLI_DATA_ROOT={}\nBMCLI_LOGTO_ENDPOINT={}\nBMCLI_LOGTO_CLIENT_ID={}\nBMCLI_LOGTO_RESOURCE={}\n",
        quoted(env),
        quoted(data),
        DEFAULT_LOGTO_ENDPOINT,
        DEFAULT_LOGTO_CLIENT_ID,
        quoted(DEFAULT_LOGTO_RESOURCE)
    );
    if template.len() > 64 * 1024 {
        bail!("全局 .env 模板超过64KB。");
    }
    fs::create_dir_all(parent).context("无法创建用户配置目录。")?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(bootstrap_file)
        .map_err(|_| anyhow!("无法新建全局 .env；已存在的文件不会覆盖。"))?;
    if file
        .write_all(template.as_bytes())
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = fs::remove_file(bootstrap_file);
        bail!("无法保存全局 .env。");
    }
    discover_at(bootstrap_file)
}
pub fn configure(_cwd: &Path, env_root: &Path, data_root: &Path) -> Result<Layout> {
    configure_at(&bootstrap_path()?, env_root, data_root)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn platform_user_roots_are_independent_of_installation_directory() {
        let d = tempfile::tempdir().unwrap();
        let vars = BTreeMap::from([
            ("APPDATA", d.path().join("app").into_os_string()),
            ("HOME", d.path().join("home").into_os_string()),
            ("XDG_CONFIG_HOME", d.path().join("xdg").into_os_string()),
        ]);
        for (os, base) in [
            ("windows", d.path().join("app")),
            ("macos", d.path().join("home/Library/Application Support")),
            ("linux", d.path().join("xdg")),
        ] {
            assert_eq!(
                app_home_with(os, |k| vars.get(k).cloned()).unwrap(),
                base.join("boring-moke-cli")
            );
        }
    }
    #[test]
    fn missing_bootstrap_uses_two_default_trees_without_creating_files() {
        let d = tempfile::tempdir().unwrap();
        let layout = discover_at(&d.path().join(".env")).unwrap();
        assert_eq!(layout.env_root, d.path().join("env"));
        assert_eq!(layout.data_root, d.path().join("data"));
        assert_eq!(layout.logto_endpoint, DEFAULT_LOGTO_ENDPOINT);
        assert_eq!(layout.logto_client_id, DEFAULT_LOGTO_CLIENT_ID);
        assert_eq!(layout.logto_resource, DEFAULT_LOGTO_RESOURCE);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }
    #[test]
    fn roots_survive_discovery_and_bootstrap_cannot_be_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join(".env");
        let l = configure_at(&file, Path::new("custom-env"), Path::new("custom-data")).unwrap();
        assert_eq!(l.env_root, d.path().join("custom-env"));
        assert_eq!(
            discover_at(&file).unwrap().data_root,
            d.path().join("custom-data")
        );
        let before = fs::read(&file).unwrap();
        assert!(String::from_utf8_lossy(&before).contains(&format!(
            "BMCLI_LOGTO_RESOURCE=\"{}\"",
            DEFAULT_LOGTO_RESOURCE
        )));
        assert!(configure_at(&file, Path::new("other"), Path::new("other")).is_err());
        assert_eq!(fs::read(file).unwrap(), before);
    }
    #[test]
    fn public_identity_settings_and_strict_keys_are_supported() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join(".env");
        fs::write(&f,"BMCLI_ENV_ROOT=env\nBMCLI_DATA_ROOT=data\nBMCLI_LOGTO_ENDPOINT=https://auth.example.test/\nBMCLI_LOGTO_CLIENT_ID=public-client\nBMCLI_LOGTO_RESOURCE=urn:test-api\n").unwrap();
        let l = discover_at(&f).unwrap();
        assert_eq!(l.logto_endpoint, "https://auth.example.test");
        assert_eq!(l.logto_client_id, "public-client");
        assert_eq!(l.logto_resource, "urn:test-api");
        for text in [
            "UNKNOWN=value\n",
            "BMCLI_ENV_ROOT=one\nBMCLI_ENV_ROOT=two\n",
        ] {
            fs::write(&f, text).unwrap();
            assert!(discover_at(&f).is_err());
        }
    }
}
