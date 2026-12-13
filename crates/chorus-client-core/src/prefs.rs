//! A client's own preference files (TUI.md open question 5, owner: TOML in `~/.config/chorus/`):
//! the shape is the client's (the TUI's `tui.toml` and `keys.toml`), the reading and writing
//! are shared. A missing file is the defaults; a broken file is an error naming the file and the
//! line, never silently replaced. Writes go to a temp file first, then a rename, so a crash
//! never leaves half a file.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PrefsError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path}: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("{path}: can't be written as TOML: {message}")]
    Write { path: PathBuf, message: String },
}

/// `~/.config/chorus` (the XDG config dir on Linux).
pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("chorus"))
}

/// The file's contents, or `T::default()` when there is no file.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> Result<T, PrefsError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(source) => return Err(PrefsError::Io { path: path.to_owned(), source }),
    };
    toml::from_str(&text).map_err(|e| PrefsError::Parse { path: path.to_owned(), message: e.to_string() })
}

/// Write `value` to `path` (creating its directory), atomically.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), PrefsError> {
    let text = toml::to_string_pretty(value)
        .map_err(|e| PrefsError::Write { path: path.to_owned(), message: e.to_string() })?;
    let io = |source| PrefsError::Io { path: path.to_owned(), source };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text).map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct P {
        volume: u8,
        art: String,
    }

    #[test]
    fn missing_is_default_round_trip_and_errors_name_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/tui.toml");
        assert_eq!(load::<P>(&path).unwrap(), P::default());
        let p = P { volume: 70, art: "sixel".into() };
        save(&path, &p).unwrap();
        assert_eq!(load::<P>(&path).unwrap(), p);
        std::fs::write(&path, "volume = 'loud'\n").unwrap();
        let err = load::<P>(&path).unwrap_err().to_string();
        assert!(err.contains("tui.toml") && err.contains("volume"), "{err}");
        // Unknown keys are kept out by the client's own serde attributes, partial files fill in.
        std::fs::write(&path, "art = 'off'\n").unwrap();
        assert_eq!(load::<P>(&path).unwrap(), P { volume: 0, art: "off".into() });
    }
}
