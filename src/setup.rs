//! Interactive first-run setup. All prompts use stderr; only the caller emits results.
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use crate::config;

const MAX_INPUT_BYTES: usize = 4096;

fn absolute(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_owned()
    } else {
        base.join(path)
    }
}
fn prompt(writer: &mut impl Write, text: &str) -> Result<()> {
    writer
        .write_all(text.as_bytes())
        .context("Cannot display the setup prompt")?;
    writer.flush().context("Cannot flush the setup prompt")
}
fn line(reader: &mut impl BufRead) -> Result<String> {
    let mut bytes = Vec::new();
    loop {
        let available = reader.fill_buf().context("Cannot read setup input")?;
        if available.is_empty() {
            if bytes.is_empty() {
                bail!("Setup input ended before completion; no configuration was written");
            }
            break;
        }
        let count = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|at| at + 1)
            .unwrap_or(available.len());
        let finished = available[count - 1] == b'\n';
        if bytes.len() + count > MAX_INPUT_BYTES + 2 {
            bail!("Setup input exceeds the 4096-byte limit");
        }
        bytes.extend_from_slice(&available[..count]);
        reader.consume(count);
        if finished {
            break;
        }
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    if bytes.len() > MAX_INPUT_BYTES {
        bail!("Setup input exceeds the 4096-byte limit");
    }
    let text = String::from_utf8(bytes).context("Setup input must be UTF-8 text")?;
    if text.chars().any(char::is_control) {
        bail!("Setup input must not contain control characters");
    }
    Ok(text)
}
fn path_choice(raw: &str, default: &Path) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(default.to_owned());
    }
    let value = if let Some(quote @ ('\'' | '"')) = trimmed.chars().next() {
        if trimmed.len() < 2 || !trimmed.ends_with(quote) {
            bail!("A quoted path must have a closing quote");
        }
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    if value.is_empty() {
        bail!("A directory or file path cannot be empty");
    }
    if value.starts_with('~') {
        bail!("Enter an absolute path instead of ~; shell expansion is not performed");
    }
    Ok(PathBuf::from(value))
}
fn check_key(key: &str) -> Result<()> {
    if key.len() > config::MAX_API_KEY_BYTES
        || key.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        bail!(
            "API Key must contain at most 4096 bytes and no whitespace or control characters; leave it empty to set it later"
        );
    }
    Ok(())
}
fn validate_literal_path(path: &Path) -> Result<()> {
    let text = path.to_str().context("Setup paths must be valid UTF-8")?;
    if text.is_empty() || text.chars().any(char::is_control) {
        bail!("Setup paths must be nonempty and contain no control characters");
    }
    #[cfg(windows)]
    for component in path.components() {
        if matches!(component,std::path::Component::Normal(name) if name.to_str().is_some_and(|name|name.ends_with([' ', '.'])))
        {
            bail!("Windows path components must not end with a space or period");
        }
    }
    Ok(())
}
fn validate_data_path(path: &Path, env_file: &Path) -> Result<()> {
    validate_literal_path(path)?;
    if path.starts_with(env_file) {
        bail!("The data directory cannot be the .env file path or a directory beneath that file");
    }
    match std::fs::metadata(path) {
        Ok(metadata) if !metadata.is_dir() => {
            bail!("The selected data path exists and is not a directory")
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => bail!("Cannot inspect the data directory; check its path and permissions"),
    }
}
fn ensure_writable_data(path: &Path) -> Result<bool> {
    let existed = path.is_dir();
    std::fs::create_dir_all(path)
        .map_err(|_| anyhow!("Cannot create the data directory; choose a writable path"))?;
    let probe = tempfile::Builder::new()
        .prefix(".bmcli-setup-check-")
        .tempfile_in(path)
        .map_err(|_| anyhow!("The data directory is not writable; choose a different path"))?;
    probe
        .close()
        .map_err(|_| anyhow!("Cannot remove the data-directory write check"))?;
    Ok(!existed)
}
fn shell_quote(value: &Path) -> String {
    let value = value.to_string_lossy();
    if cfg!(windows) {
        format!("'{}'", value.replace('\'', "''"))
    } else {
        format!("'{}'", value.replace('\'', "'\"'\"'"))
    }
}
fn next_command(env_file: &Path, data_override: Option<&Path>, key_configured: bool) -> String {
    let mut command = format!("bmcli --env-file {}", shell_quote(env_file));
    if let Some(data) = data_override {
        command.push_str(&format!(" --data-dir {}", shell_quote(data)));
    }
    command.push_str(if key_configured {
        " ig doctor"
    } else {
        " ig config set-key"
    });
    command
}
fn finish(
    writer: &mut impl Write,
    status: &str,
    env_file: &Path,
    data: &Path,
    key_configured: bool,
    created: (bool, bool),
    data_override: Option<&Path>,
) -> Result<Value> {
    let next = next_command(env_file, data_override, key_configured);
    prompt(
        writer,
        &format!(
            "\n.env: {}\nData: {}\nAPI Key: {}\nContinue with: {next}\nUse --env-file with this path when starting from another application. No network request was sent.\n",
            env_file.display(),
            data.display(),
            if key_configured {
                "configured (hidden)"
            } else {
                "not set; use config set-key later"
            }
        ),
    )?;
    Ok(
        json!({"status":status,"feature":"image-generator","env_file":env_file,"data_dir":data,
        "key_configured":key_configured,"env_created":created.0,"data_created":created.1,"next_command":next}),
    )
}
fn existing(
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    cwd: &Path,
    env_file: &Path,
    data_override: Option<&Path>,
) -> Result<Value> {
    let settings = config::inspect(cwd, Some(env_file))?;
    let data = data_override.unwrap_or(&settings.data_dir);
    validate_data_path(data, env_file)?;
    let configured = settings.key_source != "missing";
    prompt(
        writer,
        &format!(
            "Existing .env: {}\nExisting settings and API Key will be preserved.\n",
            env_file.display()
        ),
    )?;
    if data.is_dir() {
        ensure_writable_data(data)?;
        return finish(
            writer,
            "ready",
            env_file,
            data,
            configured,
            (false, false),
            data_override,
        );
    }
    prompt(
        writer,
        &format!("Create the data directory at {}? [Y/n]: ", data.display()),
    )?;
    let answer = line(reader)?.trim().to_ascii_lowercase();
    if matches!(answer.as_str(), "n" | "no") {
        prompt(
            writer,
            "Setup cancelled. The existing .env was not changed.\n",
        )?;
        return Ok(
            json!({"status":"cancelled","feature":"image-generator","env_file":env_file,"data_dir":data,
            "key_configured":configured,"env_created":false,"data_created":false,
            "next_command":next_command(env_file,data_override,configured)}),
        );
    }
    if !matches!(answer.as_str(), "" | "y" | "yes") {
        bail!("Enter Y or N; the existing .env was not changed");
    }
    let created = ensure_writable_data(data)?;
    finish(
        writer,
        "configured",
        env_file,
        data,
        configured,
        (false, created),
        data_override,
    )
}

fn run_standalone_with_io(
    cwd: &Path,
    env_file: Option<&Path>,
    data_dir: Option<&Path>,
    reader: &mut impl BufRead,
    secret_reader: &mut impl FnMut() -> Result<String>,
    writer: &mut impl Write,
) -> Result<Value> {
    let initial = config::env_path(cwd, env_file)?;
    validate_literal_path(&initial)?;
    if data_dir.is_some_and(|path| path.as_os_str().is_empty()) {
        bail!("A data directory path cannot be empty");
    }
    let data_override = data_dir.map(|path| absolute(cwd, path));
    prompt(
        writer,
        "BoringMokeCli setup\nChoose a local .env file and a writable data directory. This setup does not use the network.\n",
    )?;
    match std::fs::metadata(&initial) {
        Ok(metadata) => {
            if !metadata.is_file() {
                bail!("The selected .env path exists and is not a file");
            }
            return existing(reader, writer, cwd, &initial, data_override.as_deref());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => bail!("Cannot inspect the .env path; check its permissions"),
    }
    prompt(writer, &format!(".env file [{}]: ", initial.display()))?;
    let selected = absolute(cwd, &path_choice(&line(reader)?, &initial)?);
    validate_literal_path(&selected)?;
    match std::fs::metadata(&selected) {
        Ok(metadata) => {
            if !metadata.is_file() {
                bail!("The selected .env path exists and is not a file");
            }
            return existing(reader, writer, cwd, &selected, data_override.as_deref());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => bail!("Cannot inspect the selected .env path; check its permissions"),
    }
    let parent = selected
        .parent()
        .context("The selected .env path has no parent directory")?;
    let default_data = data_override
        .clone()
        .unwrap_or_else(|| PathBuf::from(".bmcli-data"));
    let default_resolved = absolute(parent, &default_data);
    prompt(
        writer,
        &format!(
            "Data directory [{}]\nRelative paths are resolved beside the selected .env file; shell variables are not expanded.\nData path: ",
            default_resolved.display()
        ),
    )?;
    let stored_data = path_choice(&line(reader)?, &default_data)?;
    let data = absolute(parent, &stored_data);
    validate_data_path(&data, &selected)?;
    prompt(writer, "API Key (hidden; leave empty to set it later): ")?;
    let key = secret_reader()
        .map_err(|_| anyhow!("Cannot read the hidden API Key; no configuration was written"))?;
    prompt(writer, "\n")?;
    // Validate the entire answer before creating a directory or configuration file.
    check_key(&key)?;
    let created = ensure_writable_data(&data)?;
    config::configure_with_data(cwd, Some(&selected), None, None, Some(&stored_data))
        .context("Could not create the selected .env; any existing file was preserved")?;
    if !key.is_empty() {
        config::set_key(cwd,Some(&selected),&key)
            .map_err(|_| anyhow!("The .env was created, but the API Key could not be saved. Use config set-key with this .env path"))?;
    }
    finish(
        writer,
        "configured",
        &selected,
        &data,
        !key.is_empty(),
        (true, created),
        None,
    )
}

pub fn run(cwd: &Path, env_file: Option<&Path>, data_dir: Option<&Path>) -> Result<Value> {
    let stdin = std::io::stdin();
    let stderr = std::io::stderr();
    run_with_io(
        cwd,
        env_file,
        data_dir,
        &mut stdin.lock(),
        &mut || rpassword::read_password().context("Cannot read hidden input"),
        &mut stderr.lock(),
    )
}

fn global_next(data_override: Option<&Path>, has_key: bool) -> String {
    let mut command = String::from("bmcli");
    if let Some(data) = data_override {
        command.push_str(&format!(" --data-dir {}", shell_quote(data)));
    }
    command.push_str(if has_key {
        " ig doctor"
    } else {
        " ig config set-key"
    });
    command
}
fn run_global_with_io(
    cwd: &Path,
    initial: crate::paths::Layout,
    data_dir: Option<&Path>,
    reader: &mut impl BufRead,
    secret_reader: &mut impl FnMut() -> Result<String>,
    writer: &mut impl Write,
    create_layout: &mut impl FnMut(&Path, &Path) -> Result<crate::paths::Layout>,
) -> Result<Value> {
    if data_dir.is_some_and(|path| path.as_os_str().is_empty()) {
        bail!("A data directory path cannot be empty");
    }
    let bootstrap_exists = initial.bootstrap_file.is_file();
    let parent = initial
        .bootstrap_file
        .parent()
        .context("Global .env has no parent")?;
    prompt(
        writer,
        "BoringMokeCli global setup\nConfiguration and data use two separate directory trees. No network request is sent.\n",
    )?;
    let mut layout = initial.clone();
    if bootstrap_exists {
        prompt(
            writer,
            &format!(
                "Global .env: {}\nEnv root: {}\nData root: {}\nExisting global settings will be preserved.\n",
                layout.bootstrap_file.display(),
                layout.env_root.display(),
                layout.data_root.display()
            ),
        )?;
    } else {
        prompt(
            writer,
            &format!("Env root [{}]: ", initial.env_root.display()),
        )?;
        layout.env_root = absolute(parent, &path_choice(&line(reader)?, &initial.env_root)?);
        prompt(
            writer,
            &format!("Data root [{}]: ", initial.data_root.display()),
        )?;
        layout.data_root = absolute(parent, &path_choice(&line(reader)?, &initial.data_root)?);
    }
    validate_literal_path(&layout.bootstrap_file)?;
    validate_data_path(&layout.env_root, &layout.bootstrap_file)?;
    validate_data_path(&layout.data_root, &layout.bootstrap_file)?;
    if layout.env_root == layout.data_root {
        bail!("Env root and data root must be different directories");
    }
    let feature_file = layout.feature_env_file();
    validate_literal_path(&feature_file)?;
    let feature_exists = match std::fs::metadata(&feature_file) {
        Ok(meta) => {
            if !meta.is_file() {
                bail!("The feature .env path is not a file");
            }
            true
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => bail!("Cannot inspect the feature .env"),
    };
    let settings = config::inspect_layout(&layout, None)?;
    let override_data = data_dir.map(|path| absolute(cwd, path));
    let actual_data = override_data.as_deref().unwrap_or(&settings.data_dir);
    validate_data_path(actual_data, &feature_file)?;
    let canonical_data = layout.feature_data_dir();
    let directories_ready = canonical_data.is_dir()
        && actual_data.is_dir()
        && crate::paths::OPERATIONS.iter().all(|operation| {
            canonical_data.join(operation).is_dir() && actual_data.join(operation).is_dir()
        });
    let mut key = String::new();
    if !feature_exists {
        prompt(writer, "API Key (hidden; leave empty to set it later): ")?;
        key = secret_reader()
            .map_err(|_| anyhow!("Cannot read hidden input; no configuration was written"))?;
        prompt(writer, "\n")?;
        check_key(&key)?;
    } else {
        prompt(
            writer,
            &format!(
                "Feature .env: {}\nExisting feature settings and API Key will be preserved.\n",
                feature_file.display()
            ),
        )?;
        if bootstrap_exists && !directories_ready {
            prompt(writer, "Create missing feature/data directories? [Y/n]: ")?;
            let answer = line(reader)?.trim().to_ascii_lowercase();
            if matches!(answer.as_str(), "n" | "no") {
                return Ok(
                    json!({"status":"cancelled","feature":"image-generator","bootstrap_file":layout.bootstrap_file,"env_root":layout.env_root,"data_root":layout.data_root,"env_file":feature_file,"data_dir":actual_data,"next_command":"bmcli ig config setup"}),
                );
            }
            if !matches!(answer.as_str(), "" | "y" | "yes") {
                bail!("Enter Y or N; existing configuration was not changed");
            }
        }
    }
    // All answers (including an optional Key) have been checked before any mkdir.
    ensure_writable_data(&layout.env_root)?;
    ensure_writable_data(&layout.data_root)?;
    let data_created = ensure_writable_data(&canonical_data)?;
    ensure_writable_data(actual_data)?;
    for operation in crate::paths::OPERATIONS {
        ensure_writable_data(&layout.env_root.join("image-generator").join(operation))?;
        ensure_writable_data(&canonical_data.join(operation))?;
        if actual_data != canonical_data {
            ensure_writable_data(&actual_data.join(operation))?;
        }
    }
    if !bootstrap_exists {
        layout = create_layout(&layout.env_root, &layout.data_root)?;
    }
    if !feature_exists {
        config::configure_with_data(cwd, Some(&feature_file), None, None, None)?;
        if !key.is_empty() {
            config::set_key(cwd, Some(&feature_file), &key).map_err(|_| {
                anyhow!(
                    "Feature .env was created, but Key saving failed. Run bmcli ig config set-key"
                )
            })?;
        }
    }
    let current = config::inspect_layout(&layout, None)?;
    let has_key = current.key_source != "missing";
    let next = global_next(override_data.as_deref(), has_key);
    prompt(
        writer,
        &format!(
            "\nGlobal .env: {}\nEnv root: {}\nData root: {}\nFeature .env: {}\nContinue with: {next}\nNo network request was sent.\n",
            layout.bootstrap_file.display(),
            layout.env_root.display(),
            layout.data_root.display(),
            feature_file.display()
        ),
    )?;
    Ok(
        json!({"status":if !bootstrap_exists||!feature_exists||!directories_ready{"configured"}else{"ready"},"feature":"image-generator","bootstrap_file":layout.bootstrap_file,"env_root":layout.env_root,"data_root":layout.data_root,"env_file":feature_file,"data_dir":override_data.as_ref().unwrap_or(&current.data_dir),"key_configured":has_key,"env_created":!feature_exists,"data_created":data_created,"next_command":next}),
    )
}
fn run_with_io(
    cwd: &Path,
    env_file: Option<&Path>,
    data_dir: Option<&Path>,
    reader: &mut impl BufRead,
    secret_reader: &mut impl FnMut() -> Result<String>,
    writer: &mut impl Write,
) -> Result<Value> {
    if env_file.is_some() {
        return run_standalone_with_io(cwd, env_file, data_dir, reader, secret_reader, writer);
    }
    let initial = crate::paths::discover(cwd)?;
    run_global_with_io(
        cwd,
        initial,
        data_dir,
        reader,
        secret_reader,
        writer,
        &mut |env, data| crate::paths::configure(cwd, env, data),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn global_wizard(
        cwd: &Path,
        bootstrap: &Path,
        answers: &str,
        key: &str,
    ) -> Result<(Value, String)> {
        let initial = crate::paths::discover_at(bootstrap)?;
        let mut output = Vec::new();
        let value = run_global_with_io(
            cwd,
            initial,
            None,
            &mut Cursor::new(answers.as_bytes()),
            &mut || Ok(key.to_owned()),
            &mut output,
            &mut |env, data| crate::paths::configure_at(bootstrap, env, data),
        )?;
        Ok((value, String::from_utf8(output).unwrap()))
    }
    #[test]
    fn global_setup_persists_two_roots_and_creates_both_feature_trees() {
        let d = tempfile::tempdir().unwrap();
        let boot = d.path().join("app/.env");
        let (value, output) = global_wizard(
            d.path(),
            &boot,
            "chosen-env\nchosen-data\n",
            "GLOBAL_DUMMY_KEY",
        )
        .unwrap();
        let layout = crate::paths::discover_at(&boot).unwrap();
        assert_eq!(layout.env_root, d.path().join("app/chosen-env"));
        assert_eq!(layout.data_root, d.path().join("app/chosen-data"));
        assert_eq!(
            config::inspect_layout(&layout, None).unwrap().data_dir,
            layout.feature_data_dir()
        );
        assert_eq!(
            config::inspect_layout(&layout, None)
                .unwrap()
                .api_key()
                .unwrap(),
            "GLOBAL_DUMMY_KEY"
        );
        for op in crate::paths::OPERATIONS {
            assert!(layout.env_root.join("image-generator").join(op).is_dir());
            assert!(layout.feature_data_dir().join(op).is_dir());
        }
        assert!(
            !value["next_command"]
                .as_str()
                .unwrap()
                .contains("--env-file")
        );
        assert!(!output.contains("GLOBAL_DUMMY_KEY"));
        assert!(
            !std::fs::read_to_string(layout.feature_env_file())
                .unwrap()
                .contains("BMCLI_DATA_DIR=\"")
        );
    }
    #[test]
    fn global_existing_bootstrap_and_feature_file_are_not_rewritten() {
        let d = tempfile::tempdir().unwrap();
        let boot = d.path().join("app/.env");
        let layout =
            crate::paths::configure_at(&boot, Path::new("env"), Path::new("data")).unwrap();
        config::configure_with_data(d.path(), Some(&layout.feature_env_file()), None, None, None)
            .unwrap();
        config::set_key(
            d.path(),
            Some(&layout.feature_env_file()),
            "PRESERVED_DUMMY",
        )
        .unwrap();
        let before_boot = std::fs::read(&boot).unwrap();
        let before_feature = std::fs::read(layout.feature_env_file()).unwrap();
        let initial = crate::paths::discover_at(&boot).unwrap();
        let mut output = Vec::new();
        let value = run_global_with_io(
            d.path(),
            initial,
            None,
            &mut Cursor::new(b"\n"),
            &mut || panic!("existing feature Key cannot be requested"),
            &mut output,
            &mut |_, _| panic!("bootstrap cannot be rewritten"),
        )
        .unwrap();
        assert_eq!(std::fs::read(boot).unwrap(), before_boot);
        assert_eq!(
            std::fs::read(layout.feature_env_file()).unwrap(),
            before_feature
        );
        assert_eq!(value["key_configured"], true);
    }
    #[test]
    fn invalid_global_key_creates_neither_bootstrap_nor_directories() {
        let d = tempfile::tempdir().unwrap();
        let boot = d.path().join("app/.env");
        assert!(global_wizard(d.path(), &boot, "\n\n", "INVALID KEY").is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }
    #[test]
    fn global_setup_empty_key_uses_default_feature_inheritance() {
        let d = tempfile::tempdir().unwrap();
        let boot = d.path().join("app/.env");
        let (value, _) = global_wizard(d.path(), &boot, "\n\n", "").unwrap();
        assert_eq!(value["key_configured"], false);
        assert_eq!(value["next_command"], "bmcli ig config set-key");
        let layout = crate::paths::discover_at(&boot).unwrap();
        let settings = config::inspect_layout(&layout, None).unwrap();
        assert_eq!(settings.data_dir, layout.data_root.join("image-generator"));
    }
    fn wizard(
        cwd: &Path,
        file: &Path,
        data: Option<&Path>,
        answers: &str,
        key: &str,
    ) -> Result<(Value, String)> {
        let mut output = Vec::new();
        let value = run_with_io(
            cwd,
            Some(file),
            data,
            &mut Cursor::new(answers.as_bytes()),
            &mut || Ok(key.to_owned()),
            &mut output,
        )?;
        Ok((value, String::from_utf8(output).unwrap()))
    }
    fn write_config(file: &Path, data: &str) {
        std::fs::write(file,format!("# keep this exact file\nBMCLI_API_KEY=DUMMY_EXISTING_KEY\nBMCLI_BASE_URL=https://api.example.test\nBMCLI_IMAGE_MODEL=gpt-image-2-c\nBMCLI_DATA_DIR={data}\n")).unwrap();
    }
    #[test]
    fn creates_selected_env_and_relative_data_with_no_key_or_network() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        let (value, output) = wizard(d.path(), &file, None, "\n\n", "").unwrap();
        assert_eq!(value["status"], "configured");
        assert_eq!(value["key_configured"], false);
        assert_eq!(value["env_created"], true);
        assert!(d.path().join(".bmcli-data").is_dir());
        assert_eq!(
            config::inspect(d.path(), Some(&file)).unwrap().key_source,
            "missing"
        );
        assert!(
            value["next_command"]
                .as_str()
                .unwrap()
                .contains("--env-file")
        );
        assert!(output.contains("config set-key"));
    }
    #[test]
    fn custom_env_location_and_data_are_saved_without_pointer_files_or_key_output() {
        let d = tempfile::tempdir().unwrap();
        let initial = d.path().join("unused.env");
        let key = "DUMMY_KEY#with$characters'and\"quotes";
        let (value, output) =
            wizard(d.path(), &initial, None, "nested/chosen.env\ncache\n", key).unwrap();
        let selected = d.path().join("nested/chosen.env");
        assert_eq!(value["env_file"], json!(selected));
        assert_eq!(
            config::inspect(d.path(), Some(&selected))
                .unwrap()
                .api_key()
                .unwrap(),
            key
        );
        assert!(d.path().join("nested/cache").is_dir());
        assert!(!initial.exists());
        assert!(!output.contains(key));
        assert!(!value.to_string().contains(key));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }
    #[test]
    fn existing_env_is_preserved_and_only_missing_data_is_created() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        write_config(&file, "data");
        let before = std::fs::read(&file).unwrap();
        let mut output = Vec::new();
        let value = run_with_io(
            d.path(),
            Some(&file),
            None,
            &mut Cursor::new(b"\n"),
            &mut || panic!("existing credentials must not be requested"),
            &mut output,
        )
        .unwrap();
        assert!(d.path().join("data").is_dir());
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert_eq!(value["env_created"], false);
        assert_eq!(value["key_configured"], true);
        assert!(
            !String::from_utf8(output)
                .unwrap()
                .contains("DUMMY_EXISTING_KEY")
        );
    }
    #[test]
    fn existing_ready_env_needs_no_input_and_leaves_no_write_probe() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        write_config(&file, "data");
        std::fs::create_dir(d.path().join("data")).unwrap();
        let (value, _) = wizard(d.path(), &file, None, "", "").unwrap();
        assert_eq!(value["status"], "ready");
        assert_eq!(value["data_created"], false);
        assert_eq!(std::fs::read_dir(d.path().join("data")).unwrap().count(), 0);
    }
    #[test]
    fn declining_creation_does_not_change_existing_env_or_create_data() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        write_config(&file, "data");
        let before = std::fs::read(&file).unwrap();
        let (value, _) = wizard(d.path(), &file, None, "n\n", "").unwrap();
        assert_eq!(value["status"], "cancelled");
        assert!(!d.path().join("data").exists());
        assert_eq!(std::fs::read(file).unwrap(), before);
    }
    #[test]
    fn invalid_or_oversized_keys_create_no_env_or_data() {
        for key in [
            "DUMMY KEY".to_owned(),
            "DUMMY\nKEY".to_owned(),
            "x".repeat(config::MAX_API_KEY_BYTES + 1),
        ] {
            let d = tempfile::tempdir().unwrap();
            let file = d.path().join("selected.env");
            assert!(wizard(d.path(), &file, None, "\n\n", &key).is_err());
            assert!(!file.exists());
            assert!(!d.path().join(".bmcli-data").exists());
        }
    }
    #[test]
    fn data_override_for_existing_env_is_carried_in_the_next_command() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        write_config(&file, "original-data");
        let before = std::fs::read(&file).unwrap();
        let (value, _) =
            wizard(d.path(), &file, Some(Path::new("override-data")), "y\n", "").unwrap();
        assert!(d.path().join("override-data").is_dir());
        assert!(!d.path().join("original-data").exists());
        assert!(
            value["next_command"]
                .as_str()
                .unwrap()
                .contains("--data-dir")
        );
        assert_eq!(std::fs::read(file).unwrap(), before);
    }
    #[test]
    fn long_path_empty_quoted_path_and_end_of_input_fail_without_side_effects() {
        for answers in [
            format!("{}\n", "x".repeat(MAX_INPUT_BYTES + 1)),
            "\"\"\n".into(),
            String::new(),
        ] {
            let d = tempfile::tempdir().unwrap();
            let file = d.path().join("selected.env");
            assert!(wizard(d.path(), &file, None, &answers, "").is_err());
            assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        }
    }
    #[test]
    fn file_in_place_of_data_is_rejected_before_secret_input() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        std::fs::write(d.path().join("not-a-directory"), b"keep").unwrap();
        let mut output = Vec::new();
        let result = run_with_io(
            d.path(),
            Some(&file),
            None,
            &mut Cursor::new(b"\nnot-a-directory\n"),
            &mut || panic!("invalid data must fail before Key input"),
            &mut output,
        );
        assert!(result.is_err());
        assert!(!file.exists());
    }
    #[test]
    fn selecting_an_existing_alternate_env_never_requests_or_replaces_its_key() {
        let d = tempfile::tempdir().unwrap();
        let initial = d.path().join("unused.env");
        let selected = d.path().join("selected.env");
        write_config(&selected, "data");
        let before = std::fs::read(&selected).unwrap();
        let mut output = Vec::new();
        let value = run_with_io(
            d.path(),
            Some(&initial),
            None,
            &mut Cursor::new(b"selected.env\ny\n"),
            &mut || panic!("selected existing env must preserve Key"),
            &mut output,
        )
        .unwrap();
        assert_eq!(value["env_file"], json!(selected));
        assert!(!initial.exists());
        assert_eq!(std::fs::read(selected).unwrap(), before);
    }
    #[cfg(unix)]
    #[test]
    fn quoted_data_paths_preserve_intentional_spaces() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        let (_, _) = wizard(d.path(), &file, None, "\n\" folder \"\n", "").unwrap();
        assert!(d.path().join(" folder ").is_dir());
        assert_eq!(
            config::inspect(d.path(), Some(&file)).unwrap().data_dir,
            d.path().join(" folder ")
        );
    }
    #[test]
    fn quoted_path_input_preserves_spaces_instead_of_trimming_the_value() {
        assert_eq!(
            path_choice("\" folder \"", Path::new("default")).unwrap(),
            PathBuf::from(" folder ")
        );
    }
    #[test]
    fn input_limit_allows_exact_maximum_and_crlf() {
        let expected = "x".repeat(MAX_INPUT_BYTES);
        let mut reader = Cursor::new(format!("{expected}\r\n"));
        assert_eq!(line(&mut reader).unwrap(), expected);
    }
    #[test]
    fn invalid_global_data_path_is_rejected_before_creating_anything() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        for data in [Path::new("bad\nfolder"), Path::new("")] {
            assert!(wizard(d.path(), &file, Some(data), "\n\n", "").is_err());
            assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        }
    }
    #[cfg(unix)]
    #[test]
    fn non_utf8_global_data_path_is_rejected_without_creating_a_directory() {
        use std::os::unix::ffi::OsStringExt;
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("selected.env");
        let data = PathBuf::from(std::ffi::OsString::from_vec(b"invalid-\xff".to_vec()));
        assert!(wizard(d.path(), &file, Some(&data), "\n\n", "").is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }
}
