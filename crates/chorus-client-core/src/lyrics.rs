//! Lyrics for players (docs/design/LYRICS.md §9): a recording's versions from the server, kept
//! on disk so a song heard online shows its words offline later, and the pure "which line now".
//!
//! * **Fetch:** `GET /api/library/recordings/{id}/lyrics` (online in CLIENT-CORE's offline plan:
//!   lyrics are not part of the mirror; this cache is their offline answer).
//! * **Cache:** `<dir>/<recording>.json`, written atomically after every successful fetch, so
//!   a later scan's or provider's change is picked up the next time the song plays online.
//!   Offline (the server unreachable), the cached answer is used; without one, the error is the
//!   caller's to retry.
//! * **Kept songs:** the offline worker brings the words of every song it keeps ([`LyricsStore::bring`]),
//!   so they are here without the song having been opened.
//! * **The app's page** asks through its bridge, which tells the store what the server said
//!   ([`LyricsStore::heard`]) and answers from it without the server ([`LyricsStore::answer`]).
//! * **Look now** (G-220): when the server has no synced version, `load` asks it once per song
//!   per session to look the song up now (`POST …/lyrics/fetch`; the server's provider, never
//!   the internet from here: the owner's rule, 2026-12-11), and answers the versions after it.
//!   What wasn't found is not asked for again until the next session; a look nobody answered is, and is an error
//!   where the song has no words at all.
//! * **Following:** [`current_line`] is the domain's binary search with the version's offset
//!   and a small lead ([`LEAD_MS`]), so a line lights up as it starts to be sung, not after.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chorus_domain::id::RecordingUid;
use chorus_domain::lyrics::{Lyrics, LyricsKind};
use chorus_domain::time::Position;
use chorus_wire::lyrics::{LyricsFetchOutcome, LyricsFetchResult, LyricsList, LyricsOwnIn, LyricsSayIn};
use thiserror::Error;

use crate::api::{Admission, Api, Failure};
use crate::cover::{read_if_exists, write_atomically};

/// How far ahead of the stamp a line becomes current (tuna's feel: 0.2 s).
pub const LEAD_MS: i64 = 200;

#[derive(Debug, Error)]
pub enum LyricsError {
    #[error(transparent)]
    Api(#[from] Failure),
    #[error("the lyrics services don't answer right now")]
    Unanswered,
    #[error("lyrics cache: {0}")]
    Io(#[from] std::io::Error),
}

impl Api {
    /// A recording's lyrics versions, best first.
    pub async fn recording_lyrics(&self, id: RecordingUid) -> Result<LyricsList, Failure> {
        self.get(&format!("api/library/recordings/{id}/lyrics")).await
    }

    /// Ask the server to look the recording's lyrics up now; what it did and the versions after.
    pub async fn fetch_recording_lyrics(&self, id: RecordingUid) -> Result<LyricsFetchResult, Failure> {
        self.send::<(), _>(reqwest::Method::POST, &format!("api/library/recordings/{id}/lyrics/fetch"), None).await
    }

    /// Move the lines of one version, or have it stand first; the versions after it.
    pub async fn say_recording_lyrics(&self, id: RecordingUid, say: &LyricsSayIn) -> Result<LyricsList, Failure> {
        self.send(reqwest::Method::PUT, &format!("api/library/recordings/{id}/lyrics"), Some(say)).await
    }

    /// Keep the person's own words for a recording, or take them back; the versions after it.
    pub async fn write_own_lyrics(&self, id: RecordingUid, own: &LyricsOwnIn) -> Result<LyricsList, Failure> {
        self.send(reqwest::Method::PUT, &format!("api/library/recordings/{id}/lyrics/own"), Some(own)).await
    }
}

/// The lyrics of one server, cached on disk.
#[derive(Debug, Clone)]
pub struct LyricsStore {
    api: Api,
    dir: PathBuf,
    /// Recordings already looked up now this session (shared by clones).
    asked: Arc<Mutex<HashSet<RecordingUid>>>,
}

impl LyricsStore {
    pub fn new(api: Api, dir: PathBuf) -> Self {
        Self { api, dir, asked: Arc::default() }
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
                let list = self.look_now_if_unsynced(recording, list).await?;
                self.keep(recording, &list)?;
                Ok(list)
            }
            Err(f @ (Failure::Unreachable(_) | Failure::Away(_))) => cached(&path)?.ok_or(LyricsError::Api(f)),
            Err(f) => Err(f.into()),
        }
    }

    /// Say it on the server, and keep the versions as they stand then.
    pub async fn say(&self, recording: RecordingUid, say: &LyricsSayIn) -> Result<LyricsList, LyricsError> {
        let list = self.api.say_recording_lyrics(recording, say).await?;
        self.keep(recording, &list)?;
        Ok(list)
    }

    fn keep(&self, recording: RecordingUid, list: &LyricsList) -> std::io::Result<()> {
        let json = serde_json::to_vec(list).map_err(std::io::Error::other)?;
        write_atomically(&self.cached_path(recording), &json)
    }

    /// Have the recording's words here for later. Only a song without any is looked up now: this runs
    /// for hundreds of songs at once.
    pub(crate) async fn bring(&self, recording: RecordingUid) -> Result<(), LyricsError> {
        let mut list = self.api.recording_lyrics(recording).await?;
        if list.versions.is_empty() {
            // Nobody waits for them: they are asked for again another day.
            list = self.look_now_if_unsynced(recording, list.clone()).await.unwrap_or(list);
        }
        Ok(self.keep(recording, &list)?)
    }

    /// Whether [`Self::bring`] has something to do: nothing is here, or "no words" was said a while ago.
    pub(crate) fn lacks(&self, recording: RecordingUid) -> bool {
        let path = self.cached_path(recording);
        match cached(&path) {
            Ok(Some(list)) if list.versions.is_empty() => std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .map_or(true, |at| at.elapsed().is_ok_and(|age| age > ASK_AGAIN)),
            Ok(Some(_)) => false,
            Ok(None) | Err(_) => true,
        }
    }

    /// The server answered `path` with `body`: lyrics in it are kept.
    pub fn heard(&self, path: &str, body: &[u8]) {
        let Some((recording, looked_up)) = asked_for(path) else { return };
        let list = if looked_up {
            serde_json::from_slice::<LyricsFetchResult>(body).map(|r| r.lyrics)
        } else {
            serde_json::from_slice(body)
        };
        let kept = list.map_err(std::io::Error::other).and_then(|list| self.keep(recording, &list));
        if let Err(e) = kept {
            tracing::warn!(%recording, error = %e, "lyrics: couldn't be kept on this device");
        }
    }

    /// Without the server: the answer to `path`, when it asks for lyrics that are here.
    pub fn answer(&self, path: &str) -> Option<Vec<u8>> {
        let (recording, _) = asked_for(path).filter(|(_, looked_up)| !looked_up)?;
        serde_json::to_vec(&cached(&self.cached_path(recording)).ok()??).ok()
    }
}

/// "No words" is asked again after this long: the server's own search goes on.
const ASK_AGAIN: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// The recording whose lyrics `path` asks for, and whether it has them looked up now.
fn asked_for(path: &str) -> Option<(RecordingUid, bool)> {
    let path = path.split('?').next()?.trim_start_matches('/');
    let (id, rest) = path.strip_prefix("api/library/recordings/")?.split_once('/')?;
    let looked_up = match rest {
        "lyrics" | "lyrics/own" => false,
        "lyrics/fetch" => true,
        _ => return None,
    };
    Some((id.parse().ok()?, looked_up))
}

/// Whether `path` asks for a recording's lyrics.
pub fn is_asked(path: &str) -> bool {
    asked_for(path).is_some()
}

impl LyricsStore {
    /// `list`, or the versions after the server looked the song up now when `list` has nothing
    /// synced (and this session hasn't asked about it yet). Without any words an answer that didn't come is an error,
    /// not "no words", and is asked for again.
    async fn look_now_if_unsynced(&self, recording: RecordingUid, list: LyricsList) -> Result<LyricsList, LyricsError> {
        if !needs_look(&list) || !self.asked().insert(recording) {
            return Ok(list);
        }
        let nothing = list.versions.is_empty();
        match self.api.fetch_recording_lyrics(recording).await {
            Ok(r) if nothing && r.outcome == LyricsFetchOutcome::Unavailable => {
                self.asked().remove(&recording);
                Err(LyricsError::Unanswered)
            }
            Ok(r) => {
                tracing::debug!(%recording, outcome = ?r.outcome, "lyrics looked up now");
                Ok(r.lyrics)
            }
            Err(e) if nothing && e.admission() == Admission::Retry => {
                self.asked().remove(&recording);
                Err(e.into())
            }
            Err(e) => {
                tracing::debug!(%recording, error = %e, "lyrics look-up failed; keeping what the server had");
                Ok(list)
            }
        }
    }

    fn asked(&self) -> MutexGuard<'_, HashSet<RecordingUid>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Nothing synced and no instrumental verdict: worth asking the server to look now.
pub fn needs_look(list: &LyricsList) -> bool {
    !list
        .versions
        .iter()
        .filter_map(|v| v.content.to_lyrics())
        .any(|l| matches!(l, Lyrics::Instrumental) || l.sync() != chorus_domain::lyrics::LyricsSync::None)
}

/// A cached answer; an unreadable one counts as none (it is rewritten on the next fetch).
fn cached(path: &Path) -> std::io::Result<Option<LyricsList>> {
    Ok(read_if_exists(path)?.and_then(|b| serde_json::from_slice(&b).ok()))
}

/// The version a player follows: the first (best) one, as the domain type, with its offset.
pub fn best(list: &LyricsList) -> Option<(Lyrics, i64)> {
    list.versions.iter().find_map(|v| v.content.to_lyrics().map(|l| (l, v.offset_ms)))
}

/// Lines of two versions as far apart as this are the same one.
const SAME_LINE_MS: i64 = 500;

/// The lines of [`best`] in Latin letters by the song's own romanised version, which goes before any reading a
/// machine makes. Empty when it has none, or one whose lines aren't those shown; `None` for a line without.
pub fn own_latin(list: &LyricsList) -> Vec<Option<String>> {
    let Some(shown) = list.versions.iter().find(|v| v.content.to_lyrics().is_some()) else { return Vec::new() };
    if shown.kind != LyricsKind::Original {
        return Vec::new();
    }
    let lines = timed_lines(shown.content.to_lyrics(), shown.offset_ms);
    let romanised = list.versions.iter().filter(|v| v.kind == LyricsKind::Romanised);
    romanised
        .map(|v| beside(&lines, &timed_lines(v.content.to_lyrics(), v.offset_ms)))
        .find(|l| !l.is_empty())
        .unwrap_or_default()
}

/// Every line with the time it is heard at.
fn timed_lines(lyrics: Option<Lyrics>, offset_ms: i64) -> Vec<(Option<i64>, String)> {
    match lyrics {
        Some(Lyrics::Synced(s)) => {
            let at = |ms: u64| i64::try_from(ms).unwrap_or(i64::MAX).saturating_sub(offset_ms);
            s.lines().iter().map(|l| (Some(at(l.at().0)), l.text().to_owned())).collect()
        }
        Some(Lyrics::Plain(p)) => p.lines().iter().map(|l| (None, l.clone())).collect(),
        Some(Lyrics::Instrumental) | None => Vec::new(),
    }
}

/// `other`'s line for each of `lines`: the one after the other when both have as many, else by their times. Empty
/// when fewer than half find one.
fn beside(lines: &[(Option<i64>, String)], other: &[(Option<i64>, String)]) -> Vec<Option<String>> {
    let said = |l: &&(Option<i64>, String)| !l.1.trim().is_empty();
    let (count, theirs) = (lines.iter().filter(said).count(), other.iter().filter(said).count());
    let mut in_turn = other.iter().filter(said);
    let near = |at: i64| {
        let apart = |l: &&(Option<i64>, String)| l.0.map_or(i64::MAX, |t| t.saturating_sub(at).saturating_abs());
        other.iter().filter(said).min_by_key(apart).filter(|l| apart(l) <= SAME_LINE_MS)
    };
    let one = |l: &(Option<i64>, String)| {
        said(&l).then(|| if count == theirs { in_turn.next() } else { l.0.and_then(near) })?.map(|o| o.1.clone())
    };
    let found: Vec<Option<String>> = lines.iter().map(one).collect();
    // The same words again (a line of the original in Latin letters) say nothing new.
    let matched = found.iter().flatten().count();
    let news = |(l, o): (&(Option<i64>, String), Option<String>)| o.filter(|o| o.trim() != l.1.trim());
    if matched * 2 < count || matched == 0 { Vec::new() } else { lines.iter().zip(found).map(news).collect() }
}

/// The index of the line being sung at `position`: synced lyrics only (plain lyrics have no
/// current line; a UI scrolls them with the song's progress). `offset_ms` is the version's
/// (positive = sooner).
pub fn current_line(lyrics: &Lyrics, offset_ms: i64, position: Position) -> Option<usize> {
    let Lyrics::Synced(s) = lyrics else { return None };
    let shifted = i64::try_from(position.0).unwrap_or(i64::MAX).saturating_add(offset_ms).saturating_add(LEAD_MS);
    s.line_at(Position(u64::try_from(shifted.max(0)).unwrap_or(0)))
}

/// Where to seek so that line `index` is the one being sung (the inverse of [`current_line`])
/// [G-221]; `None` for lyrics without times.
pub fn line_start(lyrics: &Lyrics, offset_ms: i64, index: usize) -> Option<Position> {
    let Lyrics::Synced(s) = lyrics else { return None };
    let at = i64::try_from(s.lines().get(index)?.at().0).unwrap_or(i64::MAX).saturating_sub(offset_ms);
    Some(Position(u64::try_from(at.max(0)).unwrap_or(0)))
}

/// How many lines a reader can move through (an instrumental has none).
pub fn line_count(lyrics: &Lyrics) -> usize {
    match lyrics {
        Lyrics::Instrumental => 0,
        Lyrics::Synced(s) => s.lines().len(),
        Lyrics::Plain(p) => p.lines().len(),
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::lyrics::parse;

    use super::*;

    #[test]
    fn seeking_to_a_line_makes_it_the_sung_one() {
        let l = synced();
        for offset in [-1_500, 0, 700] {
            for i in 0..line_count(&l) {
                let at = line_start(&l, offset, i).unwrap();
                assert_eq!(current_line(&l, offset, at), Some(i), "line {i}, offset {offset}");
            }
        }
        assert_eq!(line_start(&l, 0, 3), None, "past the end");
        let plain = parse("a\nb").lyrics.unwrap();
        assert_eq!((line_count(&plain), line_start(&plain, 0, 1)), (2, None));
    }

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
    fn a_songs_own_romanised_version_stands_under_its_lines() {
        let list = |romanised: &str| -> LyricsList {
            let version = |kind: &str, text: &str| {
                let content = chorus_wire::lyrics::LyricsContent::from(&parse(text).lyrics.unwrap());
                serde_json::json!({"id": "01a283d6-c9cb-751b-b04c-4a70347e3644", "kind": kind, "source": "file",
                    "language": null, "offset_ms": 0, "content": content})
            };
            let versions = [
                version("original", "[00:10.00]夜\n[00:20.00]\n[00:30.00]Oh\n[00:40.00]星"),
                version("romanised", romanised),
            ];
            serde_json::from_value(serde_json::json!({
                "recording": "01a283d6-c9cb-751b-b04c-4a70347e3644", "versions": versions,
            }))
            .unwrap()
        };
        let own = |text: &str| own_latin(&list(text));
        let both = [Some("Yo".to_owned()), None, None, Some("Hoshi".to_owned())];
        assert_eq!(own("Yo\nOh\nHoshi"), both, "without times, line for line");
        assert_eq!(own("[00:05.00]Title\n[00:10.20]Yo\n[00:30.00]Oh\n[00:40.00]Hoshi"), both, "by their times");
        assert_eq!(own("One\nTwo"), Vec::<Option<String>>::new(), "other lines: no guess");
    }

    #[test]
    fn only_songs_without_synced_words_or_a_verdict_are_looked_up() {
        use chorus_wire::lyrics::{LyricsContent, LyricsDto};
        let dto = |text: &str| LyricsDto {
            id: "x".into(),
            kind: chorus_domain::lyrics::LyricsKind::Original,
            source: chorus_domain::lyrics::LyricsSource::File,
            language: None,
            offset_ms: 0,
            first: false,
            text: None,
            content: LyricsContent::from(&parse(text).lyrics.unwrap()),
        };
        let list = |v: Vec<LyricsDto>| LyricsList { recording: RecordingUid::from_u128(1), versions: v };
        assert!(needs_look(&list(vec![])), "nothing at all");
        assert!(needs_look(&list(vec![dto("just words")])), "plain only");
        assert!(!needs_look(&list(vec![dto("just words"), dto("[00:01.00] timed")])), "a synced one");
        assert!(!needs_look(&list(vec![dto("[au: instrumental]")])), "a verdict");
    }

    /// The app's page showed no words without a connection (owner, 2026-12-17): nothing kept them.
    #[test]
    fn what_the_page_was_told_is_there_without_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let api = Api::new("http://127.0.0.1:9", "key".into()).unwrap();
        let store = LyricsStore::new(api, dir.path().join("lyrics"));
        let (one, two) = (RecordingUid::from_u128(1), RecordingUid::from_u128(2));
        let at = |id: RecordingUid| format!("/api/library/recordings/{id}/lyrics");
        let words = |id: RecordingUid, text: &str| {
            let content = chorus_wire::lyrics::LyricsContent::from(&parse(text).lyrics.unwrap());
            serde_json::json!({"recording": id, "versions": [{"id": "x", "kind": "original", "source": "file",
                "language": null, "offset_ms": 0, "content": content}]})
        };
        let told = |body: &serde_json::Value| serde_json::to_vec(body).unwrap();
        assert_eq!(store.answer(&at(one)), None, "never heard");
        assert!(store.lacks(one));

        store.heard(&at(one), &told(&words(one, "[00:01.00] timed")));
        let found = serde_json::json!({"outcome": "found", "lyrics": words(two, "[00:02.00] looked up")});
        store.heard(&format!("{}/fetch", at(two)), &told(&found));
        for (id, said) in [(one, "timed"), (two, "looked up")] {
            let body = store.answer(&at(id)).unwrap();
            assert_eq!(serde_json::from_slice::<LyricsList>(&body).unwrap().recording, id);
            assert!(String::from_utf8(body).unwrap().contains(said));
            assert!(!store.lacks(id));
            assert_eq!(store.answer(&format!("{}/fetch", at(id))), None, "nothing is looked up without the server");
        }
        store.heard(&format!("{}/own", at(one)), &told(&words(one, "written by hand")));
        assert!(String::from_utf8(store.answer(&at(one)).unwrap()).unwrap().contains("written by hand"));
        store.heard(&at(one), b"<html>a login page</html>");
        assert!(store.answer(&at(one)).is_some(), "what isn't lyrics changes nothing");
        assert_eq!(store.answer(&format!("/api/library/recordings/{one}/copies")), None);
    }

    #[test]
    fn plain_and_instrumental_have_no_current_line() {
        assert_eq!(current_line(&parse("just words").lyrics.unwrap(), 0, Position(5_000)), None);
        assert_eq!(current_line(&Lyrics::Instrumental, 0, Position(5_000)), None);
    }
}
