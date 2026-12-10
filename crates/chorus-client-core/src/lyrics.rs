//! Lyrics for players (docs/design/LYRICS.md §9): a recording's versions from the server, kept
//! on disk so a song heard online shows its words offline later, and the pure "which line now".
//!
//! * **Fetch:** `GET /api/library/recordings/{id}/lyrics` (online in CLIENT-CORE's offline plan:
//!   lyrics are not part of the mirror; this cache is their offline answer).
//! * **Cache:** `<dir>/<recording>.json`, written atomically after every successful fetch, so
//!   a later scan's or provider's change is picked up the next time the song plays online.
//!   Offline (the server unreachable), the cached answer is used; without one, the error is the
//!   caller's to retry.
//! * **Following:** [`current_line`] is the domain's binary search with the version's offset
//!   and a small lead ([`LEAD_MS`]), so a line lights up as it starts to be sung, not after.

use std::path::{Path, PathBuf};

use chorus_domain::id::RecordingUid;
use chorus_domain::lyrics::Lyrics;
use chorus_domain::time::Position;
use chorus_wire::lyrics::LyricsList;
use thiserror::Error;

use crate::api::{Api, Failure};
use crate::cover::{read_if_exists, write_atomically};

/// How far ahead of the stamp a line becomes current (tuna's feel: 0.2 s).
pub const LEAD_MS: i64 = 200;

#[derive(Debug, Error)]
pub enum LyricsError {
    #[error(transparent)]
    Api(#[from] Failure),
    #[error("lyrics cache: {0}")]
    Io(#[from] std::io::Error),
}

impl Api {
    /// A recording's lyrics versions, best first.
    pub async fn recording_lyrics(&self, id: RecordingUid) -> Result<LyricsList, Failure> {
        self.get(&format!("api/library/recordings/{id}/lyrics")).await
    }
}

/// The lyrics of one server, cached on disk.
#[derive(Debug, Clone)]
pub struct LyricsStore {
    api: Api,
    dir: PathBuf,
}

impl LyricsStore {
    pub fn new(api: Api, dir: PathBuf) -> Self {
        Self { api, dir }
    }

    pub fn cached_path(&self, recording: RecordingUid) -> PathBuf {
        self.dir.join(format!("{recording}.json"))
    }

    /// The recording's versions: from the server (then cached), else, when the server can't be
    /// reached, from the cache. Any other failure (404, refused) is returned as is.
    pub async fn load(&self, recording: RecordingUid) -> Result<LyricsList, LyricsError> {
        let path = self.cached_path(recording);
        match self.api.recording_lyrics(recording).await {
            Ok(list) => {
                let json = serde_json::to_vec(&list).map_err(|e| LyricsError::Io(std::io::Error::other(e)))?;
                write_atomically(&path, &json)?;
                Ok(list)
            }
            Err(f @ Failure::Unreachable(_)) => cached(&path)?.ok_or(LyricsError::Api(f)),
            Err(f) => Err(f.into()),
        }
    }
}

/// A cached answer; an unreadable one counts as none (it is rewritten on the next fetch).
fn cached(path: &Path) -> std::io::Result<Option<LyricsList>> {
    Ok(read_if_exists(path)?.and_then(|b| serde_json::from_slice(&b).ok()))
}

/// The version a player follows: the first (best) one, as the domain type, with its offset.
pub fn best(list: &LyricsList) -> Option<(Lyrics, i64)> {
    list.versions.iter().find_map(|v| v.content.to_lyrics().map(|l| (l, v.offset_ms)))
}

/// The index of the line being sung at `position`: synced lyrics only (plain lyrics have no
/// current line; a UI scrolls them with the song's progress). `offset_ms` is the version's
/// (positive = sooner).
pub fn current_line(lyrics: &Lyrics, offset_ms: i64, position: Position) -> Option<usize> {
    let Lyrics::Synced(s) = lyrics else { return None };
    let shifted = i64::try_from(position.0).unwrap_or(i64::MAX).saturating_add(offset_ms).saturating_add(LEAD_MS);
    s.line_at(Position(u64::try_from(shifted.max(0)).unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use chorus_domain::lyrics::parse;

    use super::*;

    fn synced() -> Lyrics {
        parse("[00:10.00] one\n[00:20.00] two\n[00:30.00] three").lyrics.unwrap()
    }

    #[test]
    fn the_current_line_leads_the_stamp_a_little() {
        let l = synced();
        assert_eq!(current_line(&l, 0, Position(0)), None, "before the first line");
        assert_eq!(current_line(&l, 0, Position(9_700)), None);
        assert_eq!(current_line(&l, 0, Position(9_800)), Some(0), "0.2 s early");
        assert_eq!(current_line(&l, 0, Position(25_000)), Some(1));
        assert_eq!(current_line(&l, 0, Position(999_000)), Some(2), "the last line stays");
        assert_eq!(current_line(&l, 1_000, Position(19_000)), Some(1), "a positive offset is sooner");
        assert_eq!(current_line(&l, -5_000, Position(12_000)), None, "a negative one later");
    }

    #[test]
    fn plain_and_instrumental_have_no_current_line() {
        assert_eq!(current_line(&parse("just words").lyrics.unwrap(), 0, Position(5_000)), None);
        assert_eq!(current_line(&Lyrics::Instrumental, 0, Position(5_000)), None);
    }
}
