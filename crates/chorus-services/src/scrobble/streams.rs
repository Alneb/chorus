//! Listen texts the library has no song for, found at the stream providers (docs/design/SCROBBLES.md
//! §"Texts not in the library"): the same judgement as a playlist entry's
//! ([`crate::discover::identify`]), so a song somebody only ever streamed is a song like any other.
//! The text and what MusicBrainz said it is (its length above all) are matched against the
//! providers' rows, then MusicBrainz's own spelling of it ("Koji Kondo" for "Kōji Kondō"); a sure row gets its place in the library and the text is linked to it. Without a
//! sure one, the best guess gets its place and is kept for the text (never linked: it doesn't count).

use chorus_domain::id::UserId;
use chorus_domain::link::{Link, LinkMethod, StreamLookup};
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::matching::fold;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream_match::{AliasRelation, AliasSource, Aliases};
use chorus_providers::stream::RemoteHit;
use chorus_store::{MbCached, RetryBefore, StoreError};
use tracing::warn;

use super::Scrobbles;
use super::resolve::is_another_song;
use crate::discover::hits::Wished;
use crate::discover::identify::{Identified, NotFound, add_library_names};
use crate::discover::on_album::OnAlbum;
use crate::error::{Result, ServiceError};
use crate::guess::{best_guess, place, voice};
use crate::playlists::{EntryLookups, Finder, FoundEntry, Looked};

/// What the providers are asked: the text as submitted, with MusicBrainz's length and ISRC where the
/// scrobbler sent none. The album stays the submitted one: MusicBrainz's may be any compilation.
fn hints(text: &ListenText, known: Option<&MbCached>) -> EntryHints {
    let hit = match known {
        Some(MbCached::Matched { hit, .. }) => Some(hit),
        Some(MbCached::NoMatch { .. }) | None => None,
    };
    let length = hit.and_then(|h| h.length);
    let isrc = text.isrc.as_ref().or_else(|| hit?.isrcs.first());
    EntryHints {
        title: Some(text.title().to_owned()),
        artist: Some(text.artist().to_owned()),
        album: text.release().map(str::to_owned),
        duration_ms: text.duration.or(length).map(|d| d.0).filter(|ms| *ms > 0),
        isrc: isrc.map(|i| i.as_str().to_owned()),
        ..EntryHints::default()
    }
}

/// The same under MusicBrainz's names for it, when they are others.
fn renamed(hints: &EntryHints, known: Option<&MbCached>) -> Option<EntryHints> {
    let Some(MbCached::Matched { hit, .. }) = known else { return None };
    let same = |a: &Option<String>, b: &str| a.as_deref().is_some_and(|a| fold(a) == fold(b));
    (!same(&hints.title, &hit.title) || !same(&hints.artist, &hit.artist)).then(|| EntryHints {
        title: Some(hit.title.clone()),
        artist: Some(hit.artist.clone()),
        ..hints.clone()
    })
}

/// What the text is looked for as, one after the other until a row is sure: as submitted, under
/// MusicBrainz's names, and both again without a length and an ISRC that are only MusicBrainz's (they may
/// be another take's, and no row would ever be as long).
pub(super) fn readings(text: &ListenText, known: Option<&MbCached>) -> Vec<EntryHints> {
    let asked = hints(text, known);
    let mut all: Vec<EntryHints> = renamed(&asked, known).into_iter().collect();
    all.insert(0, asked);
    if text.duration.is_none() && all[0].duration_ms.is_some() {
        let isrc = text.isrc.as_ref().map(|i| i.as_str().to_owned());
        let timeless: Vec<EntryHints> =
            all.iter().map(|h| EntryHints { duration_ms: None, isrc: isrc.clone(), ..h.clone() }).collect();
        all.extend(timeless);
    }
    all
}

impl Scrobbles {
    /// What the text's artist is called elsewhere: MusicBrainz's names for whom it credits, and the
    /// library's for an artist of that name.
    pub(super) async fn names_for(&self, text: &ListenText, known: Option<&MbCached>) -> Result<Aliases, StoreError> {
        let mut names = Aliases::default();
        if let Some(MbCached::Matched { hit, .. }) = known {
            for group in &hit.known_as {
                let Some((first, others)) = group.split_first() else { continue };
                for other in others {
                    names.add(first, other, AliasRelation::Same, AliasSource::MusicBrainz);
                    // A text that names one artist means this one, however it writes them.
                    if hit.known_as.len() == 1 {
                        names.add(text.artist(), other, AliasRelation::Same, AliasSource::MusicBrainz);
                    }
                }
            }
        }
        add_library_names(&self.store, text.artist(), &mut names).await?;
        Ok(names)
    }

    /// Find the stream `user`'s text `key` names; a sure one is linked, for every listen with the
    /// text. `None`: the user has nothing with that key.
    pub async fn find_stream(&self, user: UserId, key: &MessyKey, with: Finder<'_>) -> Result<Option<FoundEntry>> {
        if let Some(known) = self.store.link_of(user, key).await? {
            // Only another library has a file: the link stays, and a stream plays it.
            if self.store.is_silent_here(known.recording).await? {
                return voice(&self.store, with, known.recording).await.map(Some);
            }
            return Ok(Some(FoundEntry::Plays { recording: known.recording, kept: true }));
        }
        let Some(text) = self.store.text_of_key(user, key).await? else { return Ok(None) };
        self.look_up(user, key, &text, with).await.map(Some)
    }

    async fn look_up(&self, user: UserId, key: &MessyKey, text: &ListenText, with: Finder<'_>) -> Result<FoundEntry> {
        let known = self.store.mb_cached(key).await?;
        let wanted = Wished { title: text.title(), artist: text.artist() };
        let names = self.names_for(text, known.as_ref()).await?;
        let mut found = Identified::NotFound(NotFound::NoResult);
        // The same words again are answered from memory. What the ISRC says the song is called too counts for the
        // rows; the services aren't asked for it once more.
        let readings = readings(text, known.as_ref());
        for asked in &readings {
            let again = with.discover.identify_by(asked, &names, false).await?;
            let nothing = matches!(found, Identified::NotFound(NotFound::NoResult));
            if nothing || matches!(again, Identified::Sure(_)) {
                found = again;
            }
            if matches!(found, Identified::Sure(_) | Identified::NotFound(NotFound::NoProvider)) {
                break;
            }
        }
        let on = OnAlbum { disc: None, number: text.track_number, albums: 1 };
        let found = match with.discover.or_on_album(found, &readings[0], on).await {
            Identified::Sure(hit) => {
                let recording = place(&self.store, with, &hit, wanted)
                    .await?
                    .ok_or_else(|| ServiceError::Refused("the provider's row is not a song".into()))?;
                // The place it got may be another version's than its row says, or an old one's.
                if is_another_song(&self.store, text, known.as_ref(), recording).await? {
                    let hits = vec![*hit];
                    self.guess(user, key, &hits, (&readings, &names), with).await?;
                    self.note(user, key, StreamLookup::Unsure).await?;
                    return Ok(FoundEntry::Unsure { hits, partly: false });
                }
                let why = format!("found at a stream provider: “{}” by {}", hit.title, hit.artists.join(", "));
                let link = Link::new(recording, LinkMethod::Provider, why)
                    .map_err(|e| ServiceError::Refused(e.to_string()))?;
                let mut tx = self.store.write().await?;
                let kept = tx.link_key(user, key, &link).await?;
                tx.note_text_lookup(user, key, StreamLookup::Found).await?;
                tx.commit().await?;
                return Ok(FoundEntry::Plays { recording, kept });
            }
            Identified::Unsure { hits, partly } => FoundEntry::Unsure { hits, partly },
            Identified::NotFound(why) => FoundEntry::NotFound(why),
        };
        if let FoundEntry::Unsure { hits, .. } = &found {
            self.guess(user, key, hits, (&readings, &names), with).await?;
        }
        let outcome = match found {
            // Nobody answered: not an answer, so nothing is remembered.
            FoundEntry::NotFound(NotFound::NoProvider) => return Ok(found),
            FoundEntry::Unsure { partly: true, .. } | FoundEntry::NotFound(NotFound::Partly) => StreamLookup::Failed,
            FoundEntry::Unsure { .. } => StreamLookup::Unsure,
            _ => StreamLookup::NoResult,
        };
        self.note(user, key, outcome).await?;
        Ok(found)
    }

    /// Keep the best of `hits` as a guess for the text, linked to nothing.
    async fn guess(
        &self,
        user: UserId,
        key: &MessyKey,
        hits: &[RemoteHit],
        (asked, names): (&[EntryHints], &Aliases),
        with: Finder<'_>,
    ) -> Result<()> {
        if let Some(guess) = best_guess(&self.store, with, hits, asked, names).await? {
            let mut tx = self.store.write().await?;
            tx.keep_text_guess(user, key, &guess).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    pub(super) async fn note(&self, user: UserId, key: &MessyKey, outcome: StreamLookup) -> Result<()> {
        let mut tx = self.store.write().await?;
        tx.note_text_lookup(user, key, outcome).await?;
        tx.commit().await?;
        Ok(())
    }

    /// One pass of the background lookup: up to `budget` texts of everybody, loves without a listen
    /// first (half of it at most), then the most listened, never tried or due again by `retry`. `pause` between two keeps the
    /// providers' rate limits.
    pub async fn look_up_streams(
        &self,
        with: Finder<'_>,
        retry: RetryBefore,
        budget: u32,
        pause: std::time::Duration,
    ) -> Result<EntryLookups> {
        let mut due = self.store.loves_to_look_up(retry, budget.div_ceil(2)).await?;
        let rest = budget.saturating_sub(u32::try_from(due.len()).unwrap_or(budget));
        due.extend(self.store.texts_to_look_up(retry, rest).await?);
        EntryLookups::pass(due, budget, pause, move |t| async move {
            match self.look_up(t.user, &t.key, &t.text, with).await {
                Ok(FoundEntry::Plays { .. }) => Ok(Looked::Found),
                Ok(FoundEntry::NotFound(NotFound::NoProvider)) => Ok(Looked::NoProvider),
                Ok(FoundEntry::Unsure { .. } | FoundEntry::NotFound(_)) => Ok(Looked::Nothing),
                Err(e) => {
                    warn!(key = t.key.as_str(), error = %e, "looking up a listen's song failed");
                    self.note(t.user, &t.key, StreamLookup::Failed).await?;
                    Ok(Looked::Nothing)
                }
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::{Isrc, Mbid};
    use chorus_domain::matching::MbRecording;
    use chorus_domain::time::DurationMs;

    use super::*;

    #[test]
    fn a_length_that_is_only_musicbrainzs_is_tried_and_let_go() {
        let hit = MbRecording {
            mbid: Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e").unwrap(),
            title: "Dragon Roost Island".into(),
            artist: "Kōji Kondō".into(),
            length: Some(DurationMs(100_000)),
            releases: vec![],
            isrcs: vec![Isrc::parse("JPN702000001").unwrap()],
            known_as: vec![],
        };
        let known = MbCached::Matched { hit, score: 1.0, why: String::new() };
        let mut text = ListenText::new("Koji Kondo", "Dragon Roost Island", None).unwrap();
        let of = |t: &ListenText| {
            let all = readings(t, Some(&known));
            all.into_iter().map(|h| (h.artist.unwrap(), h.duration_ms)).collect::<Vec<_>>()
        };
        let as_sent = "Koji Kondo".to_owned();
        // The two spellings fold alike: nothing new to ask for.
        assert_eq!(of(&text), [(as_sent.clone(), Some(100_000)), (as_sent.clone(), None)]);
        let codes = |t: &ListenText| readings(t, Some(&known)).into_iter().map(|h| h.isrc).collect::<Vec<_>>();
        assert_eq!(codes(&text), [Some("JPN702000001".into()), None], "nor its ISRC");
        text.isrc = Some(Isrc::parse("JPN702000002").unwrap());
        assert_eq!(codes(&text), vec![Some("JPN702000002".to_owned()); 2], "the scrobbler's own stays");
        text.duration = Some(DurationMs(130_000));
        assert_eq!(of(&text), [(as_sent, Some(130_000))], "its own length counts");
    }
}
