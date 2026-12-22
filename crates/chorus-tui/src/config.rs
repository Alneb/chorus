//! The TUI's own files in `~/.config/chorus/` (TUI.md open question 5): `tui.toml` (how the
//! screen looks, the last volume) and `keys.toml` (rebinding, [`crate::action::Keymap`]). Reading
//! and writing are client-core's (`prefs`); the shapes are the TUI's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chorus_client_core::accent::Background;
use chorus_client_core::prefs::{self, PrefsError};
use chorus_client_core::sorting::{Choice, ListKind};
use serde::{Deserialize, Serialize};

/// Which graphics protocol draws covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Art {
    /// Ask the terminal (ratatui-image's choice: sixel on foot), plus sixel on Konsole, which
    /// ratatui-image skips (`art::decide`); half-blocks otherwise, with the reason shown once.
    #[default]
    Auto,
    Sixel,
    Kitty,
    Iterm2,
    Halfblocks,
    /// No covers (the column still shows titles).
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    pub const fn background(self) -> Background {
        match self {
            Self::Dark => Background::Dark,
            Self::Light => Background::Light,
        }
    }
}

/// `tui.toml`. Every key is optional.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub art: Art,
    /// The accent follows the shown cover (else tuna's blue-grey).
    pub accent_from_cover: bool,
    /// The terminal's background, for the accent's contrast.
    pub theme: Theme,
    /// Clicks, taps and the wheel (F9 toggles while running).
    pub mouse: bool,
    /// The player's volume when the TUI last changed it (restored at start).
    pub volume: Option<u8>,
    /// Each list's order, as last chosen (`O`).
    pub sort: BTreeMap<ListKind, Choice>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            art: Art::Auto,
            accent_from_cover: true,
            theme: Theme::Dark,
            mouse: true,
            volume: None,
            sort: BTreeMap::new(),
        }
    }
}

/// Where the files live; `None` paths (tests, no config dir) read defaults and write nothing.
#[derive(Debug, Clone, Default)]
pub struct Files {
    pub tui: Option<PathBuf>,
    pub keys: Option<PathBuf>,
}

impl Files {
    pub fn in_dir(dir: &Path) -> Self {
        Self { tui: Some(dir.join("tui.toml")), keys: Some(dir.join("keys.toml")) }
    }

    /// Where they all are.
    pub fn dir(&self) -> Option<&Path> {
        self.tui.as_deref().and_then(Path::parent)
    }

    pub fn standard() -> Self {
        prefs::config_dir().map_or_else(Self::default, |d| Self::in_dir(&d))
    }

    pub fn load(&self) -> Result<Config, PrefsError> {
        self.tui.as_deref().map_or_else(|| Ok(Config::default()), prefs::load)
    }

    pub fn save(&self, config: &Config) -> Result<(), PrefsError> {
        self.tui.as_deref().map_or(Ok(()), |p| prefs::save(p, config))
    }

    /// `keys.toml`: `"key" = "action"` pairs (in the file's key order).
    pub fn keys(&self) -> Result<BTreeMap<String, String>, PrefsError> {
        self.keys.as_deref().map_or_else(|| Ok(BTreeMap::new()), prefs::load)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_load_save_and_refuse_typos() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::in_dir(dir.path());
        assert_eq!(files.load().unwrap(), Config::default());
        let c = Config { art: Art::Sixel, volume: Some(40), ..Config::default() };
        files.save(&c).unwrap();
        assert_eq!(files.load().unwrap(), c);
        std::fs::write(dir.path().join("tui.toml"), "arts = 'sixel'\n").unwrap();
        assert!(files.load().unwrap_err().to_string().contains("arts"));
        std::fs::write(dir.path().join("keys.toml"), "\"ctrl-s\" = \"seek-forward\"\n").unwrap();
        assert_eq!(files.keys().unwrap().get("ctrl-s").map(String::as_str), Some("seek-forward"));
        assert_eq!(Files::default().load().unwrap(), Config::default());
    }
}
