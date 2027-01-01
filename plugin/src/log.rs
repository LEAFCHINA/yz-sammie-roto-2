//! Runtime directory resolution, `config.json` loading, and plugin diagnostic logging.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct PluginConfig {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub worker_dir: Option<String>,
    #[serde(default)]
    pub runtime_dir: Option<String>,
    #[serde(default)]
    pub models_dir: Option<String>,
    #[serde(default)]
    pub sessions_dir: Option<String>,
    #[serde(default)]
    pub backend: Option<String>,
}

fn non_empty_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub const DATA_DIR_NAME: &str = "YZSammieRoto2";
pub const LEGACY_DATA_DIR_NAME: &str = "SammieRoto2";

fn is_populated_data_dir(dir: &Path) -> bool {
    dir.join("config.json").is_file() || dir.join("models").is_dir() || dir.join("runtime").is_dir()
}

/// Resolves `<bae_base>/YZSammieRoto2` (preferred) vs legacy
/// `<bae_base>/SammieRoto2` (reused when populated so existing models and
/// virtualenvs remain intact without re-downloading or breaking junctions).
pub fn resolve_app_data_dir_under(bae_base: &Path) -> PathBuf {
    let preferred = bae_base.join(DATA_DIR_NAME);
    if is_populated_data_dir(&preferred) {
        return preferred;
    }
    let legacy = bae_base.join(LEGACY_DATA_DIR_NAME);
    if is_populated_data_dir(&legacy) {
        return legacy;
    }
    preferred
}

/// Resolves `<base_dir>` following `protocol.md` section 2.
pub fn app_data_dir() -> Option<PathBuf> {
    if let Some(dir) = non_empty_env("YZ_SR2_DATA_DIR") {
        return Some(dir);
    }
    if let Some(dir) = non_empty_env("SAMMIEROTO2_DATA_DIR") {
        return Some(dir);
    }
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|base| resolve_app_data_dir_under(&base.join("BAE")))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(PathBuf::from).map(|home| {
            let bae = home.join("Library").join("Application Support").join("BAE");
            resolve_app_data_dir_under(&bae)
        })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|h| h.join(".local").join("share"))
            })
            .map(|base| resolve_app_data_dir_under(&base.join("BAE")))
    }
}

pub fn read_config() -> Option<PluginConfig> {
    let cfg_path = app_data_dir()?.join("config.json");
    let bytes = fs::read(cfg_path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn resolve_runtime_dir() -> PathBuf {
    if let Some(dir) = non_empty_env("YZ_SR2_RUNTIME_DIR") {
        return dir;
    }
    if let Some(dir) = read_config()
        .and_then(|c| c.runtime_dir)
        .filter(|s| !s.trim().is_empty())
    {
        return PathBuf::from(dir);
    }
    app_data_dir()
        .map(|d| d.join("runtime").join("Sammie-Roto-2"))
        .unwrap_or_else(|| PathBuf::from("runtime").join("Sammie-Roto-2"))
}

pub fn resolve_models_dir() -> PathBuf {
    if let Some(dir) = non_empty_env("YZ_SR2_MODELS_DIR") {
        return dir;
    }
    if let Some(dir) = read_config()
        .and_then(|c| c.models_dir)
        .filter(|s| !s.trim().is_empty())
    {
        return PathBuf::from(dir);
    }
    app_data_dir()
        .map(|d| d.join("models"))
        .unwrap_or_else(|| PathBuf::from("models"))
}

pub fn resolve_sessions_dir() -> PathBuf {
    if let Some(dir) = non_empty_env("YZ_SR2_SESSIONS_DIR") {
        return dir;
    }
    if let Some(dir) = read_config()
        .and_then(|c| c.sessions_dir)
        .filter(|s| !s.trim().is_empty())
    {
        return PathBuf::from(dir);
    }
    app_data_dir()
        .map(|d| d.join("sessions"))
        .unwrap_or_else(|| PathBuf::from("sessions"))
}

pub fn session_dir(session_id: &str) -> PathBuf {
    resolve_sessions_dir().join(session_id)
}

pub fn is_runtime_installed(runtime_dir: &Path) -> bool {
    runtime_dir.join("sammie").is_dir() && runtime_dir.join("pyproject.toml").is_file()
}

pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        "{}.tmp.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        // On Windows, replacing an existing file can occasionally need removing first.
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(path);
                if fs::rename(&tmp_path, path).is_ok() {
                    return Ok(());
                }
            }
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

pub fn log_line(msg: &str) {
    let Some(dir) = app_data_dir() else {
        return;
    };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("plugin.log");
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{ts}] [pid={}] {msg}", std::process::id());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("yz_sr2_datadir_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolve_app_data_dir_prefers_new_reuses_populated_legacy_and_defaults_new() {
        let base = temp_base("rules");
        let preferred = base.join("YZSammieRoto2");
        let legacy = base.join("SammieRoto2");

        // Fresh install -> YZSammieRoto2.
        assert_eq!(resolve_app_data_dir_under(&base), preferred);

        // Empty legacy dir is ignored -> still defaults to YZSammieRoto2.
        fs::create_dir_all(&legacy).unwrap();
        assert_eq!(resolve_app_data_dir_under(&base), preferred);

        // Populated legacy dir (models/, config.json, or runtime/) -> reused cleanly.
        fs::create_dir_all(legacy.join("models")).unwrap();
        assert_eq!(resolve_app_data_dir_under(&base), legacy);

        // Both populated -> YZSammieRoto2 wins.
        fs::create_dir_all(&preferred).unwrap();
        fs::write(preferred.join("config.json"), "{}").unwrap();
        assert_eq!(resolve_app_data_dir_under(&base), preferred);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_app_data_dir_detects_runtime_and_config_markers() {
        let base = temp_base("markers");
        let legacy = base.join("SammieRoto2");
        fs::create_dir_all(legacy.join("runtime")).unwrap();
        assert_eq!(resolve_app_data_dir_under(&base), legacy);

        let _ = fs::remove_dir_all(legacy.join("runtime"));
        assert_eq!(
            resolve_app_data_dir_under(&base),
            base.join("YZSammieRoto2")
        );

        fs::write(legacy.join("config.json"), "{}").unwrap();
        assert_eq!(resolve_app_data_dir_under(&base), legacy);

        let _ = fs::remove_dir_all(&base);
    }
}
