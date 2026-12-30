use anyhow::{Context, Result};
use boosty_api::api_client::ApiClient;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::{
    env,
    sync::Mutex,
    path::{Path, PathBuf},
};
use tokio::fs;

use crate::cli;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppConfig {
    pub posts_limit: usize,
    pub access_token: String,
    pub refresh_token: String,
    pub device_id: String,
    pub comments: CommentsConfig,
    pub download_path: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CommentsConfig {
    pub enabled: bool,
    pub reply_limit: Option<u32>,
    pub limit: Option<u32>,
    pub order: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            posts_limit: 100,
            access_token: String::new(),
            refresh_token: String::new(),
            device_id: String::new(),
            comments: CommentsConfig {
                enabled: true,
                reply_limit: Some(10),
                limit: Some(300),
                // top or bottom
                order: Some("bottom".to_string()),
            },
            download_path: None,
        }
    }
}

const APP_DIR_NAME: &str = "boosty-downloader";
const CONFIG_FILE_NAME: &str = "config.json";

static CONFIG_PATH_OVERRIDE: Lazy<Mutex<Option<PathBuf>>> = Lazy::new(|| Mutex::new(None));

/// Override the config.json path for the current process (`--config`).
pub fn set_config_path_override(path: Option<PathBuf>) {
    if let Ok(mut slot) = CONFIG_PATH_OVERRIDE.lock() {
        *slot = path;
    }
}

pub fn get_config_path_override() -> Option<PathBuf> {
    CONFIG_PATH_OVERRIDE.lock().ok().and_then(|slot| slot.clone())
}

fn user_config_dir() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let appdata = env::var_os("APPDATA").context("APPDATA is not set")?;
        return Ok(PathBuf::from(appdata));
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg));
        }

        let home = env::var_os("HOME").context("HOME is not set")?;
        Ok(PathBuf::from(home).join(".config"))
    }
}

fn user_downloads_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        return env::var_os("USERPROFILE")
            .map(|home| PathBuf::from(home).join("Downloads"))
            .unwrap_or_else(|| PathBuf::from("Downloads"));
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(xdg) = env::var_os("XDG_DOWNLOAD_DIR")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg);
        }

        env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Downloads"))
            .unwrap_or_else(|| PathBuf::from("Downloads"))
    }
}

pub(crate) fn default_config_path() -> Result<PathBuf> {
    Ok(user_config_dir()?.join(APP_DIR_NAME).join(CONFIG_FILE_NAME))
}

fn configured_config_path() -> Result<(PathBuf, bool)> {
    if let Some(path) = get_config_path_override() {
        return Ok((path, false));
    }
    Ok((default_config_path()?, true))
}

/// Old location: `config.json` next to the executable.
///
/// Temporary migration for installs that stored the file beside the binary.
/// Remove once those copies have moved to [`config_path`].
fn legacy_config_path() -> Result<PathBuf> {
    let exe = env::current_exe().with_context(|| "Failed to get current executable path")?;
    let dir = exe.parent().context("Failed to get executable directory")?;

    Ok(dir.join(CONFIG_FILE_NAME))
}

async fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .await
            .with_context(|| format!("Failed to create directory '{}'", parent.display()))?;
    }

    Ok(())
}

async fn migrate_legacy_config(dest: &Path) -> Result<()> {
    let legacy = legacy_config_path()?;
    if legacy == dest || !fs::try_exists(&legacy).await? || fs::try_exists(dest).await? {
        return Ok(());
    }

    ensure_parent_dir(dest).await?;

    if fs::rename(&legacy, dest).await.is_err() {
        fs::copy(&legacy, dest).await.with_context(|| {
            format!(
                "Failed to copy config from '{}' to '{}'",
                legacy.display(),
                dest.display()
            )
        })?;
        let _ = fs::remove_file(&legacy).await;
    }

    crate::log_info!(
        "Moved config from '{}' to '{}'",
        legacy.display(),
        dest.display()
    );

    Ok(())
}

async fn load_config_at(path: &Path, migrate_legacy: bool) -> Result<AppConfig> {
    if migrate_legacy {
        migrate_legacy_config(path).await?;
    }

    if !fs::try_exists(path).await? {
        let default = AppConfig::default();
        save_config_to(path, &default).await?;
        return Ok(default);
    }

    let data = match fs::read(path).await {
        Ok(d) => d,
        Err(e) => {
            cli::error_while_loading_config(&anyhow::Error::from(e));

            return reset_config(path).await;
        }
    };

    match serde_json::from_slice::<AppConfig>(&data) {
        Ok(cfg) => Ok(cfg),
        Err(e) => {
            cli::error_while_loading_config(&anyhow::Error::from(e));

            reset_config(path).await
        }
    }
}

pub async fn load_config() -> Result<AppConfig> {
    let (path, is_default) = configured_config_path()?;
    load_config_at(&path, is_default).await
}

/// Load config from an explicit path (`--config`).
/// Legacy migration is only performed for the default config location.
pub async fn load_config_from(path: &Path) -> Result<AppConfig> {
    load_config_at(path, false).await
}

pub async fn save_config(config: &AppConfig) -> Result<()> {
    let (path, _) = configured_config_path()?;
    save_config_to(&path, config).await
}

pub async fn save_config_to(path: &Path, config: &AppConfig) -> Result<()> {
    ensure_parent_dir(path).await?;
    let data = serde_json::to_vec_pretty(config).with_context(|| "Failed to serialize config")?;

    fs::write(path, data)
        .await
        .with_context(|| format!("Failed to write config file '{}'", path.display()))?;

    Ok(())
}

async fn reset_config(path: &Path) -> Result<AppConfig> {
    let _ = fs::remove_file(path).await;

    let default = AppConfig::default();
    save_config_to(path, &default).await?;
    Ok(default)
}

/// Read a token/secret file: UTF-8, trimmed, non-empty. Errors never include content.
pub fn read_secret_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|e| {
        anyhow::anyhow!(
            "Cannot read secret file '{}': {}",
            path.display(),
            e.kind()
        )
    })?;
    let text = String::from_utf8(bytes).map_err(|_| {
        anyhow::anyhow!("Secret file '{}' is not valid UTF-8", path.display())
    })?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Secret file '{}' is empty", path.display());
    }
    Ok(trimmed.to_string())
}

/// Atomically write a token/secret file (temp file in the same directory + rename).
/// No trailing newline is written; on Unix the file gets mode 0600.
pub fn write_secret_file_atomic(path: &Path, value: &str) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&parent)
        .with_context(|| format!("Failed to create directory '{}'", parent.display()))?;
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("secret");
    let tmp = parent.join(format!(".{file_name}.tmp.{}", std::process::id()));

    let write_result = (|| -> std::io::Result<()> {
        use std::io::Write;
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?
        };
        #[cfg(not(unix))]
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(value.as_bytes())?;
        file.sync_all().ok();
        drop(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    })();
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("Failed to write secret file '{}'", path.display()));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("Failed to replace secret file '{}'", path.display()));
    }
    Ok(())
}

pub fn get_download_path(config: &AppConfig) -> PathBuf {
    match &config.download_path {
        Some(path) => PathBuf::from(path),
        None => user_downloads_dir().join(APP_DIR_NAME),
    }
}

pub async fn update_config<F>(f: F) -> Result<AppConfig>
where
    F: FnOnce(&mut AppConfig),
{
    let mut cfg = load_config().await?;

    f(&mut cfg);

    save_config(&cfg).await?;

    Ok(cfg)
}

/// Apply auth from config to the API client.
///
/// Performs a network refresh only when:
/// - refresh token + device ID are set, and
/// - access token is empty, or refresh credentials changed compared to `previous`.
///
/// Otherwise just applies the existing access token (or clears auth).
pub async fn sync_auth(
    client: &ApiClient,
    cfg: &mut AppConfig,
    previous: Option<&AppConfig>,
) -> Result<()> {
    let refreshed = sync_auth_quiet(client, cfg, previous).await?;
    if refreshed {
        cli::access_token_set(&cfg.access_token);
        cli::refresh_token_set(&cfg.refresh_token);
        cli::client_id_set(&cfg.device_id);
    } else if !cfg.access_token.is_empty() {
        cli::access_token_set(&cfg.access_token);
    }
    Ok(())
}

/// Same auth behavior as [`sync_auth`] but without printing tokens or masked
/// token lines (used by the non-interactive CLI). Returns true when the access
/// token was refreshed via the refresh token.
pub async fn sync_auth_quiet(
    client: &ApiClient,
    cfg: &mut AppConfig,
    previous: Option<&AppConfig>,
) -> Result<bool> {
    let has_refresh = !cfg.refresh_token.is_empty() && !cfg.device_id.is_empty();
    let refresh_changed = previous.is_some_and(|prev| {
        prev.refresh_token != cfg.refresh_token || prev.device_id != cfg.device_id
    });
    let needs_refresh = has_refresh && (cfg.access_token.is_empty() || refresh_changed);

    if needs_refresh {
        client
            .set_refresh_token_and_device_id(&cfg.refresh_token, &cfg.device_id)
            .await?;
        let pair = client.refresh_tokens().await?;

        cfg.access_token = pair.access_token;
        cfg.refresh_token = pair.refresh_token;
        Ok(true)
    } else if !cfg.access_token.is_empty() {
        client.set_bearer_token(&cfg.access_token).await?;
        Ok(false)
    } else {
        clear_auth(client, cfg).await?;
        Ok(false)
    }
}

/// Clear all auth credentials on the client and in the given config.
pub async fn clear_auth(client: &ApiClient, cfg: &mut AppConfig) -> Result<()> {
    client.clear_access_token().await;
    client.clear_refresh_and_device_id().await;
    cfg.access_token.clear();
    cfg.refresh_token.clear();
    cfg.device_id.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "boosty_config_{tag}_{}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn read_secret_file_trims_and_reports_path_only() {
        let dir = temp_dir("read");
        let path = dir.join("token.txt");
        std::fs::write(&path, "  secret-value-123 \r\n").unwrap();
        assert_eq!(read_secret_file(&path).unwrap(), "secret-value-123");

        let empty = dir.join("empty.txt");
        std::fs::write(&empty, " \n\t ").unwrap();
        let err = read_secret_file(&empty).unwrap_err().to_string();
        assert!(err.contains("empty.txt"), "{err}");
        assert!(err.contains("empty"));

        let missing = dir.join("missing.txt");
        let err = read_secret_file(&missing).unwrap_err().to_string();
        assert!(err.contains("missing.txt"), "{err}");
        assert!(err.contains("Cannot read"));

        let invalid = dir.join("invalid.bin");
        std::fs::write(&invalid, b"\xff\xfeSECRET_BYTES").unwrap();
        let err = read_secret_file(&invalid).unwrap_err().to_string();
        assert!(err.contains("invalid.bin"));
        assert!(!err.contains("SECRET_BYTES"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_secret_file_atomic_writes_without_newline_and_overwrites() {
        let dir = temp_dir("write");
        let path = dir.join("token.txt");
        write_secret_file_atomic(&path, "first-value").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"first-value");
        write_secret_file_atomic(&path, "second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");

        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn load_and_save_config_at_explicit_path() {
        let dir = temp_dir("load");
        let path = dir.join("nested").join("config.json");
        let cfg = load_config_from(&path).await.unwrap();
        assert_eq!(cfg.posts_limit, 100);
        assert!(cfg.access_token.is_empty());
        assert!(cfg.comments.enabled);
        assert!(path.is_file());

        let mut changed = cfg.clone();
        changed.posts_limit = 42;
        changed.download_path = Some("/tmp/lib".to_string());
        save_config_to(&path, &changed).await.unwrap();
        let reloaded = load_config_from(&path).await.unwrap();
        assert_eq!(reloaded.posts_limit, 42);
        assert_eq!(reloaded.download_path.as_deref(), Some("/tmp/lib"));

        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["posts_limit"], 42);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn config_path_override_used_by_load_and_save() {
        let dir = temp_dir("override");
        let path = dir.join("custom.json");
        set_config_path_override(Some(path.clone()));
        let res = async {
            let mut cfg = load_config().await?;
            cfg.posts_limit = 7;
            save_config(&cfg).await?;
            let reloaded = load_config().await?;
            Ok::<_, anyhow::Error>(reloaded.posts_limit)
        }
        .await;
        set_config_path_override(None);
        assert_eq!(res.unwrap(), 7);
        assert!(path.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
