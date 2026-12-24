//! The server's CD drives and what is in them, as udev wrote it down. The drives themselves are never opened for
//! this: a drive that is asked while another program reads it slows down or fails.

use std::path::{Path, PathBuf};

/// A CD drive now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    /// `sr0`.
    pub name: String,
    pub device: PathBuf,
    pub model: String,
    pub disc: Option<Disc>,
}

/// The disc in a drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disc {
    /// Another number for every disc put in.
    pub seq: u64,
    pub songs: u32,
    /// Parts of it that are files, not music.
    pub data: u32,
}

/// Where the kernel and udev say it.
#[derive(Debug, Clone)]
pub struct Places {
    pub sys: PathBuf,
    pub udev: PathBuf,
    pub dev: PathBuf,
}

impl Default for Places {
    fn default() -> Self {
        Self { sys: "/sys/class/block".into(), udev: "/run/udev/data".into(), dev: "/dev".into() }
    }
}

impl Places {
    /// The drives that can read a CD, by name.
    pub fn look(&self) -> Vec<Drive> {
        let Ok(all) = std::fs::read_dir(&self.sys) else { return Vec::new() };
        let names = all.flatten().filter_map(|e| e.file_name().into_string().ok());
        let mut drives: Vec<Drive> = names.filter(|n| n.starts_with("sr")).filter_map(|n| self.drive(n)).collect();
        drives.sort_by(|a, b| a.name.cmp(&b.name));
        drives
    }

    fn drive(&self, name: String) -> Option<Drive> {
        let at = self.sys.join(&name);
        let number = said(&at.join("dev"))?;
        let seq = said(&at.join("diskseq")).and_then(|s| s.parse().ok()).unwrap_or(0);
        let facts = std::fs::read_to_string(self.udev.join(format!("b{number}"))).ok()?;
        let (model, disc) = read(&facts, seq)?;
        Some(Drive { device: self.dev.join(&name), name, model, disc })
    }
}

fn said(path: &Path) -> Option<String> {
    Some(std::fs::read_to_string(path).ok()?.trim().to_owned())
}

/// The drive's model and its disc, from udev's facts; `None` for one that reads no CDs, as the drive a remote
/// console pretends to have.
fn read(facts: &str, seq: u64) -> Option<(String, Option<Disc>)> {
    let fact = |key: &str| {
        let line = facts.lines().find_map(|l| l.strip_prefix("E:")?.strip_prefix(key)?.strip_prefix('='));
        line.map(str::trim).filter(|v| !v.is_empty())
    };
    let count = |key: &str| fact(key).and_then(|n| n.parse().ok()).unwrap_or(0);
    let model = fact("ID_MODEL").unwrap_or("CD drive").replace('_', " ");
    if fact("ID_CDROM_CD") != Some("1") || model.to_lowercase().contains("virtual") {
        return None;
    }
    let disc = (fact("ID_CDROM_MEDIA") == Some("1")).then(|| Disc {
        seq,
        songs: count("ID_CDROM_MEDIA_TRACK_COUNT_AUDIO"),
        data: count("ID_CDROM_MEDIA_TRACK_COUNT_DATA"),
    });
    Some((model, disc))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LG: &str = "S:disk/by-id/x\nE:ID_CDROM=1\nE:ID_CDROM_CD=1\nE:ID_MODEL=BD-RE_BU40N\n";

    /// Drives as the owner's server shows them: one the remote console pretends to have, and a real one.
    #[test]
    fn a_disc_is_known_without_touching_its_drive() {
        let dir = tempfile::tempdir().unwrap();
        let places = Places { sys: dir.path().join("sys"), udev: dir.path().join("udev"), dev: "/dev".into() };
        assert_eq!(places.look(), [], "a server with neither");
        std::fs::create_dir(&places.udev).unwrap();
        let mut put = |name: &str, number: &str, facts: &str| {
            let at = places.sys.join(name);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("dev"), format!("{number}\n")).unwrap();
            std::fs::write(at.join("diskseq"), "15\n").unwrap();
            std::fs::write(places.udev.join(format!("b{number}")), facts).unwrap();
        };
        put("sda", "8:0", "E:ID_MODEL=Disk\n");
        put("sr0", "11:0", "E:ID_CDROM=1\nE:ID_CDROM_CD=1\nE:ID_MODEL=Virtual_Media\n");
        put("sr1", "11:1", LG);
        let empty = places.look();
        assert_eq!(empty.len(), 1);
        assert_eq!((empty[0].name.as_str(), empty[0].model.as_str(), empty[0].disc), ("sr1", "BD-RE BU40N", None));
        assert_eq!(empty[0].device, Path::new("/dev/sr1"));

        put("sr1", "11:1", &format!("{LG}E:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_TRACK_COUNT_AUDIO=12\n"));
        assert_eq!(places.look()[0].disc, Some(Disc { seq: 15, songs: 12, data: 0 }));
        put("sr1", "11:1", &format!("{LG}E:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_TRACK_COUNT_DATA=1\n"));
        assert_eq!(places.look()[0].disc, Some(Disc { seq: 15, songs: 0, data: 1 }), "a film");
    }
}
