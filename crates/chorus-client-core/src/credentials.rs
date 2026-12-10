//! Device keys on disk: `<config dir>/chorus/credentials.json` (e.g.
//! `~/.config/chorus/credentials.json`), one entry per server URL, file mode 0600 (written to a
//! temp file, then renamed, so a crash never leaves half a file).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use chorus_wire::login::NewDeviceKey;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CredentialsError {
    #[error("no config directory for this user (set XDG_CONFIG_HOME or HOME)")]
    NoConfigDir,
    #[error("{path}: {source}")]
    Io { path: String, source: std::io::Error },
    #[error("{path} is not valid JSON ({source}); fix or delete it")]
    Parse { path: String, source: serde_json::Error },
}

/// What is stored for one server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Stored {
    pub user: String,
    pub device_name: String,
    pub device_id: chorus_domain::id::DeviceUid,
    pub api_key: String,
}

impl Stored {
    pub fn new(key: NewDeviceKey, user: String) -> Self {
        Self { user, device_name: key.device_name, device_id: key.device_id, api_key: key.api_key }
    }
}

/// The default file.
pub fn default_path() -> Result<PathBuf, CredentialsError> {
    Ok(dirs::config_dir().ok_or(CredentialsError::NoConfigDir)?.join("chorus").join("credentials.json"))
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> CredentialsError + '_ {
    move |source| CredentialsError::Io { path: path.display().to_string(), source }
}

/// All stored keys, by server URL (an absent file is empty).
pub fn load(path: &Path) -> Result<BTreeMap<String, Stored>, CredentialsError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|source| CredentialsError::Parse { path: path.display().to_string(), source }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(io(path)(e)),
    }
}

/// Store the key for `server`, replacing an older one.
pub fn save(path: &Path, server: &str, entry: Stored) -> Result<(), CredentialsError> {
    let mut all = load(path)?;
    all.insert(server.to_owned(), entry);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io(dir))?;
    }
    let json = serde_json::to_vec_pretty(&all)
        .map_err(|source| CredentialsError::Parse { path: path.display().to_string(), source })?;
    let tmp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp).map_err(io(&tmp))?;
        f.write_all(&json).map_err(io(&tmp))?;
        f.sync_all().map_err(io(&tmp))?;
    }
    std::fs::rename(&tmp, path).map_err(io(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_saved_privately_per_server() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chorus/credentials.json");
        assert!(load(&path).unwrap().is_empty());
        let entry = |key: &str| Stored {
            user: "owner".into(),
            device_name: "tui".into(),
            device_id: chorus_domain::id::Uid::from_u128(0x7e57_000e),
            api_key: key.into(),
        };
        save(&path, "https://a", entry("chk_1")).unwrap();
        save(&path, "https://b", entry("chk_2")).unwrap();
        save(&path, "https://a", entry("chk_3")).unwrap();
        let all = load(&path).unwrap();
        assert_eq!((all.len(), all["https://a"].api_key.as_str()), (2, "chk_3"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
