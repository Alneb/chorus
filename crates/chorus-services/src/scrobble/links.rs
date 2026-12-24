//! Link management: Alistral's `unlinked` and `wrong-mapping` tools as use cases behind the
//! native API and `chorusd listens …` (docs/design/SCROBBLES.md §Link management).
//!
//! * [`Scrobbles::unlinked`]: keys without a link, most listened first, with MusicBrainz's cached
//!   answer when it was asked.
//! * [`Scrobbles::suspicious`]: automatic links whose text doesn't read like the recording they
//!   point at (Alistral compares "artist title" with Sørensen–Dice and flags anything below 1; we
//!   score with `chorus_domain::matching`, so the length counts too), worst first. One whose names are
//!   the same once read as the stream matcher reads them ([`plainly_the_same`]) is no question. A person's
//!   links are never listed: confirming a link (linking it manually to the same recording) is
//!   how one is taken off the list, like Alistral's whitelist.
//! * [`Scrobbles::link_key`] / [`Scrobbles::unlink_key`]: a person's decision, applied to every
//!   listen and like with the key; the change log tells the clients.
//! * [`Scrobbles::resolve_now`]: run the library resolver over the user's unlinked keys and
//!   likes, and wake the MusicBrainz sweep if it is on.

use chorus_domain::id::{RecordingId, UserId};
use chorus_domain::link::TextState;
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::matching::{self, Candidate, LENGTH_GRACE_MS, Score};
use chorus_domain::stream_match::{
    Aliases, Offer, OfferKind, SongOrigin, Wanted, same_artist_with, same_but_for_script, same_title, score_with,
    text_key,
};
use chorus_domain::title::{RecordingVersion, Title};
use chorus_store::{RecordingFacts, Relinked, ReviewLink, StoredLink, TextProgress, UnlinkedGroup};
use tracing::info;

use super::{ScrobbleError, Scrobbles, likes, resolve};

/// Below this score a link is listed as possibly wrong (unless the caller asks otherwise).
pub const SUSPICIOUS_BELOW: f64 = 0.9;
/// Keys and likes the on-demand resolver reads at a time.
const RESOLVE_PAGE: u32 = 10_000;

/// A link that may be wrong: the link, what it points at, and how the text scores against it.
#[derive(Debug, Clone, PartialEq)]
pub struct Suspect {
    pub link: ReviewLink,
    pub recording: RecordingFacts,
    pub score: Score,
}

/// What [`Scrobbles::resolve_now`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolveReport {
    /// Keys and likes linked by the library resolver now.
    pub linked: u32,
    /// Whether the MusicBrainz sweep was woken (it is off unless the server enables it).
    pub musicbrainz: bool,
}

/// How a listen's text scores against a library recording.
pub fn score_against(link: &ReviewLink, facts: &RecordingFacts) -> Score {
    let c = Candidate {
        titles: facts.names.titles.clone(),
        artist: facts.names.artist.clone(),
        length: facts.length,
        releases: facts.names.releases.clone(),
    };
    matching::score(&link.text, &c)
}

/// Whether a text and a song of one length say the same in other words, so that nobody has to be asked:
/// "Composer: Suite", "Tide (feat. Ana)", a remaster, the album the scrobbler named and the one the file is
/// on. The title and the artist agree as the stream matcher reads them (`names`: what else the artist is
/// called), and the version is the same. That two are a concert or a remix doesn't make them one concert or
/// one remix: then the length, the album or the very title must agree too.
fn plainly_the_same(text: &ListenText, song: &RecordingFacts, names: &Aliases) -> bool {
    let artists = [song.names.artist.clone()];
    let mut credits = vec![text.artist().to_owned(), song.names.artist.clone()];
    credits.extend(text.release().into_iter().chain(song.names.releases.iter().map(String::as_str)).map(str::to_owned));
    let near = text.duration.zip(song.length).is_some_and(|(a, b)| a.0.abs_diff(b.0) <= LENGTH_GRACE_MS);
    let on_it = text.release().map(text_key).filter(|r| !r.is_empty());
    let on_it = on_it.is_some_and(|ours| song.names.releases.iter().any(|r| text_key(r) == ours));
    let version = Title::parse(text.title()).version();
    let same_song = |title: &str| {
        Title::parse(title).version() == version
            && same_title(text.title(), title, &credits)
            && (version == RecordingVersion::Original || near || on_it || text_key(title) == text_key(text.title()))
    };
    if same_artist_with(text.artist(), &artists, names) {
        return song.names.titles.iter().any(|t| same_song(t));
    }
    // "平野" and "Hirano" can't be compared: the title, the album and the length say it.
    let wanted = Wanted {
        title: text.title(),
        artist: text.artist(),
        album: text.release(),
        duration_ms: text.duration.map(|d| d.0),
        origin: SongOrigin::Release,
    };
    song.names.titles.iter().any(|title| {
        song.names.releases.iter().any(|album| {
            let offer = Offer {
                title,
                artists: &artists,
                album: Some(album),
                duration_ms: song.length.map(|d| d.0),
                version,
                kind: OfferKind::Song,
            };
            same_song(title) && same_but_for_script(&wanted, &offer, &score_with(&wanted, &offer, names))
        })
    })
}

impl Scrobbles {
    /// `user`'s unlinked keys in `state` (`None`: all), most listened first, and how far all are.
    pub async fn unlinked(
        &self,
        user: UserId,
        state: Option<TextState>,
        limit: u32,
        offset: u32,
    ) -> Result<(Vec<UnlinkedGroup>, TextProgress), ScrobbleError> {
        let groups = self.store.unlinked_groups(user, state, limit, offset).await?;
        Ok((groups, self.store.text_progress(user).await?))
    }

    /// Automatic links scoring below `below`, or not accepted by the matcher at all, worst
    /// first (then most listened), at most `limit`. A clear match ([`Score::clear`]) is never asked
    /// about (owner, 2026-12-14), nor one that only writes the same names otherwise ([`plainly_the_same`]).
    pub async fn suspicious(&self, user: UserId, below: f64, limit: usize) -> Result<Vec<Suspect>, ScrobbleError> {
        let facts = self.store.facts_for_review(user).await?;
        let mut out = Vec::new();
        for link in self.store.links_for_review(user).await? {
            let Some(f) = facts.get(&link.recording) else { continue };
            let score = score_against(&link, f);
            if score.clear || (score.value >= below && score.accepted()) {
                continue;
            }
            if !score.another_version && self.says_the_same(&link, f).await? {
                continue;
            }
            out.push(Suspect { link, recording: f.clone(), score });
        }
        out.sort_by(|a, b| a.score.value.total_cmp(&b.score.value).then(b.link.listens.cmp(&a.link.listens)));
        out.truncate(limit);
        Ok(out)
    }

    /// [`plainly_the_same`]; what else the artist is called is looked up only where their names differ.
    async fn says_the_same(&self, link: &ReviewLink, song: &RecordingFacts) -> Result<bool, ScrobbleError> {
        if plainly_the_same(&link.text, song, &Aliases::default()) {
            return Ok(true);
        }
        if same_artist_with(link.text.artist(), std::slice::from_ref(&song.names.artist), &Aliases::default()) {
            return Ok(false);
        }
        let known = self.store.mb_cached(&link.key).await?;
        let names = self.names_for(&link.text, known.as_ref()).await?;
        Ok(plainly_the_same(&link.text, song, &names))
    }

    /// The song a text means to `user`: the one their listens of it are linked to, else the one the library
    /// is sure of. Nothing is kept.
    pub async fn song_named(&self, user: UserId, text: &ListenText) -> Result<Option<RecordingId>, ScrobbleError> {
        if let Some(link) = self.store.link_of(user, &text.key()).await? {
            return Ok(Some(link.recording));
        }
        Ok(resolve::find(&self.store, text).await?.map(|l| l.found.target))
    }

    /// What `user`'s listens of a text are linked to, and how.
    pub async fn link_of(&self, user: UserId, key: &MessyKey) -> Result<Option<StoredLink>, ScrobbleError> {
        Ok(self.store.link_of(user, key).await?)
    }

    /// A person links `key` to `recording`. `None` when the user has nothing with that key.
    pub async fn link_key(
        &self,
        user: UserId,
        key: &MessyKey,
        recording: RecordingId,
        who: &str,
    ) -> Result<Option<Relinked>, ScrobbleError> {
        let facts =
            self.store.recording_facts(recording).await?.ok_or(ScrobbleError::UnknownRecording(recording.raw()))?;
        let why = format!(
            "linked by {who} to “{} – {}”",
            facts.names.artist,
            facts.names.titles.first().map_or("", String::as_str)
        );
        let mut tx = self.store.write().await?;
        let done = tx.link_manually(user, key, recording, &why).await?;
        tx.commit().await?;
        self.relinked(user, key, done.as_ref(), "linked");
        Ok(done)
    }

    /// Say what a person did with a link; likes that moved are news for the services that get them.
    fn relinked(&self, user: UserId, key: &MessyKey, done: Option<&Relinked>, how: &str) {
        let Some(d) = done else { return };
        if d.likes > 0 || d.others > 0 {
            self.outbox_wake.notify_one();
        }
        info!(
            user = user.raw(),
            key = key.as_str(),
            listens = d.listens,
            likes = d.likes,
            others = d.others,
            how,
            "a key's link was changed by hand"
        );
    }

    /// A person removes `key`'s link; with `keep`, the resolver won't link it again until a
    /// person does. `None` when the user has nothing with that key.
    pub async fn unlink_key(
        &self,
        user: UserId,
        key: &MessyKey,
        keep: bool,
    ) -> Result<Option<Relinked>, ScrobbleError> {
        let mut tx = self.store.write().await?;
        let done = tx.unlink(user, key, keep).await?;
        tx.commit().await?;
        self.relinked(user, key, done.as_ref(), if keep { "unlinked for good" } else { "unlinked" });
        Ok(done)
    }

    /// Run the library resolver over `user`'s unlinked keys and likes now, and wake the
    /// MusicBrainz sweep (if the server runs one).
    pub async fn resolve_now(&self, user: UserId) -> Result<ResolveReport, ScrobbleError> {
        let mut linked = resolve::link_unlinked(&self.store, user, RESOLVE_PAGE).await?;
        linked += likes::link_unlinked_likes(&self.store, user, RESOLVE_PAGE).await?;
        let musicbrainz = self.musicbrainz_enabled();
        if musicbrainz {
            self.musicbrainz_wake.notify_one();
        }
        if linked > 0 {
            self.outbox_wake.notify_one();
        }
        Ok(ResolveReport { linked, musicbrainz })
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Id;
    use chorus_domain::stream_match::{AliasRelation, AliasSource};
    use chorus_domain::time::DurationMs;
    use chorus_store::RecordingNames;

    use super::*;

    fn text(artist: &str, title: &str, album: Option<&str>, secs: u64) -> ListenText {
        let mut t = ListenText::new(artist, title, album).unwrap();
        t.duration = Some(DurationMs(secs * 1000));
        t
    }

    fn song(artist: &str, title: &str, album: &str, secs: u64) -> RecordingFacts {
        let names = RecordingNames {
            id: Id::from_raw(1),
            titles: vec![title.into()],
            artist: artist.into(),
            releases: vec![album.into()],
        };
        RecordingFacts { names, length: Some(DurationMs(secs * 1000)), mbid: None }
    }

    /// Hundreds of these were asked about, "another name, another artist and another album" (owner, 2026-12-24).
    #[test]
    fn the_same_names_written_otherwise_are_no_question() {
        let none = Aliases::default();
        for (ours, theirs) in [
            (("Ana Ruiz", "Tide"), ("Ana Ruiz feat. Leo Paz", "Tide (feat. Leo Paz)")),
            (("Ana Ruiz", "Tide - 2011 Remaster"), ("Ana Ruiz", "Tide")),
            (("Ivan Brahmsky", "Brahmsky: Suite No. 2"), ("Ivan Brahmsky", "Suite No. 2")),
            (("Ana Ruiz", "Tide (Kite Remix)"), ("Ana Ruiz", "Tide - Kite Remix")),
        ] {
            let heard = text(ours.0, ours.1, Some("Harbour"), 200);
            assert!(plainly_the_same(&heard, &song(theirs.0, theirs.1, "Best Of", 201), &none), "{ours:?}");
        }
    }

    #[test]
    fn another_song_artist_or_version_is_still_asked_about() {
        let none = Aliases::default();
        for (ours, theirs) in [
            (("Ana Ruiz", "Tide"), ("Ana Ruiz", "Ebb")),
            (("Ana Ruiz", "Tide"), ("Harbour Tapes", "Tide")),
            (("Ana Ruiz", "Tide"), ("Ana Ruiz", "Tide (Slowed + Reverb)")),
            (("Ana Ruiz", "Tide"), ("Ana Ruiz", "Tide (KITE flip)")),
            // Two remixes, and nothing else says they are one.
            (("Ana Ruiz", "Tide (Kite Remix)"), ("Ana Ruiz", "Tide (Moth Remix)")),
        ] {
            let heard = text(ours.0, ours.1, Some("Harbour"), 200);
            assert!(!plainly_the_same(&heard, &song(theirs.0, theirs.1, "Best Of", 215), &none), "{ours:?}");
        }
    }

    /// A composer in two scripts: by a name known for them, or by the album and the length.
    #[test]
    fn an_artist_in_another_script_is_the_same_one() {
        let heard = text("加藤花", "Tide", Some("Harbour"), 200);
        let of = |album: &str| song("Hana Kato", "Tide", album, 201);
        assert!(plainly_the_same(&heard, &of("Harbour"), &Aliases::default()));
        assert!(!plainly_the_same(&heard, &of("Best Of"), &Aliases::default()));
        let mut names = Aliases::default();
        names.add("加藤花", "Hana Kato", AliasRelation::Same, AliasSource::Library);
        assert!(plainly_the_same(&heard, &of("Best Of"), &names));
    }
}
