//! Lyrics reads (docs/design/LYRICS.md §6–7): a recording's versions parsed and in the order
//! every adapter shows them, best first. The scan writes local versions (`scanner`), the
//! providers fetched ones (`lyrics_fetch`).

use chorus_domain::catalog::HiddenRows;
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, UserId};
use chorus_domain::lyrics::{self, Lyrics as Parsed, LyricsKind, LyricsSource, Version};
use chorus_store::{LyricsSay, StoredLyrics};
use tracing::warn;

use crate::error::{Result, ServiceError};
use crate::services::area;

area!(
    /// A recording's lyrics.
    Lyrics,
    lyrics
);

/// The longest text a person may write for a song, in bytes.
const MOST_WRITTEN: usize = 100_000;

/// One version as shown: what the store holds and its parsed text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownLyrics {
    /// Its `offset_ms` is the caller's, when they moved the lines.
    pub stored: StoredLyrics,
    pub lyrics: Parsed,
    /// The caller chose it to stand first, or wrote it and chose no other.
    pub chosen: bool,
}

impl Lyrics<'_> {
    /// Every version of a recording the caller may see: the one they chose first, else the one they wrote,
    /// then best first; an unknown or hidden recording is `NotFound`, one without lyrics an empty list.
    pub async fn of(
        &self,
        recording: Id<Recording>,
        hidden: HiddenRows,
        user: Option<UserId>,
    ) -> Result<Vec<ShownLyrics>> {
        let mut shown = self.versions(recording, hidden, user).await?;
        if chorus_store::current_library().is_some() {
            // The words in a file of somebody else's are shown, and whose they are isn't said, as with the song itself.
            let own = self.store.own_file_lyrics(recording).await?;
            for s in shown.iter_mut().filter(|s| s.stored.source.is_local() && !own.contains(&s.stored.uuid)) {
                s.stored.source = LyricsSource::Lrclib;
            }
        }
        Ok(shown)
    }

    async fn versions(
        &self,
        recording: Id<Recording>,
        hidden: HiddenRows,
        user: Option<UserId>,
    ) -> Result<Vec<ShownLyrics>> {
        if self.store.recording_detail(recording, hidden).await?.is_none() {
            return Err(ServiceError::NotFound("recording"));
        }
        let mut stored = self.store.lyrics_of(recording).await?;
        if chorus_store::current_library().is_some() {
            // What a person here wrote down is nobody's outside the first library; the caller's own come below.
            stored.retain(|s| s.source != LyricsSource::User);
        }
        let Some(user) = user else { return Ok(order(stored)) };
        stored.extend(self.store.own_lyrics(user, recording).await?);
        Ok(as_said(order(stored), &self.store.lyrics_says(user, recording).await?))
    }

    /// Move the lines of a recording's `version` (its public id) for `user`, and show it first or where
    /// it belongs; how the versions stand then.
    pub async fn say(
        &self,
        user: UserId,
        recording: Id<Recording>,
        hidden: HiddenRows,
        version: &str,
        offset_ms: i64,
        chosen: bool,
    ) -> Result<Vec<ShownLyrics>> {
        let shown = self.versions(recording, hidden, Some(user)).await?;
        let Some(it) = shown.iter().find(|s| s.stored.uuid == version) else {
            return Err(ServiceError::NotFound("lyrics"));
        };
        let mut tx = self.store.write().await?;
        tx.say_lyrics(user, recording, &it.stored, offset_ms, chosen).await?;
        tx.commit().await?;
        self.of(recording, hidden, Some(user)).await
    }

    /// Keep `text` (plain or LRC) as `user`'s own words for a recording; `None` takes theirs back. How the
    /// versions stand then. Nobody else is shown them.
    pub async fn write_own(
        &self,
        user: UserId,
        recording: Id<Recording>,
        hidden: HiddenRows,
        text: Option<&str>,
    ) -> Result<Vec<ShownLyrics>> {
        // Unknown and hidden songs are refused before anything is written.
        self.of(recording, hidden, None).await?;
        let words = match text {
            Some(t) if t.len() > MOST_WRITTEN => return Err(ServiceError::Refused("the words are too long".into())),
            // SQLite counts a text up to its first NUL.
            Some(t) => Some(
                Version::from_text(&t.replace('\0', ""), LyricsKind::Original, None)
                    .ok_or_else(|| ServiceError::Refused("there are no words in this text".into()))?,
            ),
            None => None,
        };
        let mut tx = self.store.write().await?;
        tx.write_own_lyrics(user, recording, words.as_ref()).await?;
        tx.commit().await?;
        self.of(recording, hidden, Some(user)).await
    }
}

/// `shown` as a person wants it: their timing on each version, the one they chose first, else their own.
fn as_said(mut shown: Vec<ShownLyrics>, says: &[LyricsSay]) -> Vec<ShownLyrics> {
    for s in &mut shown {
        if let Some(say) = says.iter().find(|say| say.is_of(&s.stored)) {
            s.stored.offset_ms += say.offset_ms;
            s.chosen = say.chosen;
        }
    }
    if !shown.iter().any(|s| s.chosen)
        && let Some(own) = shown.iter_mut().find(|s| s.stored.source == LyricsSource::User)
    {
        own.chosen = true;
    }
    shown.sort_by_key(|s| !s.chosen);
    shown
}

/// Parse and order versions (precedence, then newest, then id: a total order), dropping a text
/// already shown under a better source (the owner's files hold the same LRC in the tag and the
/// sidecar). A stored body that no longer parses is logged and left out.
pub fn order(stored: Vec<StoredLyrics>) -> Vec<ShownLyrics> {
    let mut shown: Vec<ShownLyrics> = stored
        .into_iter()
        .filter_map(|s| {
            let Some(l) = lyrics::parse(&s.body).lyrics else {
                warn!(version = %s.uuid, "stored lyrics hold no lyric line; left out");
                return None;
            };
            Some(ShownLyrics { stored: s, lyrics: l, chosen: false })
        })
        .collect();
    shown.sort_by(|a, b| {
        let key = |s: &ShownLyrics| lyrics::precedence(s.stored.kind, &s.lyrics, s.stored.source);
        key(a).cmp(&key(b)).then(b.stored.fetched_at.cmp(&a.stored.fetched_at)).then(a.stored.uuid.cmp(&b.stored.uuid))
    });
    let mut out: Vec<ShownLyrics> = Vec::with_capacity(shown.len());
    for s in shown {
        let twin = out
            .iter()
            .any(|o| o.stored.kind == s.stored.kind && o.stored.language == s.stored.language && o.lyrics == s.lyrics);
        if !twin {
            out.push(s);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use chorus_domain::lyrics::{Language, LyricsKind, LyricsSource};
    use chorus_domain::time::UnixMs;

    use super::*;

    fn s(uuid: &str, kind: LyricsKind, source: LyricsSource, body: &str) -> StoredLyrics {
        StoredLyrics {
            uuid: uuid.into(),
            kind,
            language: None,
            source,
            offset_ms: 0,
            body: body.into(),
            fetched_at: UnixMs(1),
        }
    }

    #[test]
    fn best_first_and_the_same_text_once() {
        use LyricsKind::{Original, Translation};
        use LyricsSource::{Embedded, File, Lrclib};
        let mut es = s("t", Translation, File, "[00:01.00] hola");
        es.language = Language::parse("es");
        let got = order(vec![
            es,
            s("plain", Original, Lrclib, "words"),
            s("tag", Original, Embedded, "[00:01.00] words"),
            s("side", Original, File, "[00:01.00] words"),
            s("empty", Original, File, "[ar: nobody]"),
        ]);
        let ids: Vec<&str> = got.iter().map(|x| x.stored.uuid.as_str()).collect();
        assert_eq!(ids, ["side", "plain", "t"], "the tag's copy of the sidecar is shown once; synced before plain");
    }
}
