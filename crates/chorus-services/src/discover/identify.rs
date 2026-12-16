//! Which stream is the song a playlist entry (or a listen) names [G-318]: search the providers for
//! its artist and title, and judge every row by title, artist, length and version with the shared
//! matcher (`chorus_domain::stream_match`, streaming rules). A sure row is taken without asking;
//! the rest are offered for a person to choose from, the likeliest first.

use std::time::Duration;

use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::{RemoteRef, TrackKind};
use chorus_domain::stream_match::{MatchProfile, Offer, OfferKind, Pick, SongOrigin, Wanted, rank, rank_versions};
use chorus_providers::stream::{Kinds, RemoteHit};

use super::{Discover, SearchStatus};
use crate::error::Result;

/// Longer than a typed search waits: nobody looks at it, and an answer is kept.
const DEADLINE: Duration = Duration::from_secs(8);
const ROWS: u8 = 10;
/// Offered to choose from when none is sure.
const OFFERED: usize = 6;

/// What the providers have for a song.
#[derive(Debug, Clone, PartialEq)]
pub enum Identified {
    /// This row is the song.
    Sure(Box<RemoteHit>),
    /// Rows that may be it, the likeliest first. `partly`: a provider was silent, and the song may be
    /// there, so this is worth asking again soon.
    Unsure {
        hits: Vec<RemoteHit>,
        partly: bool,
    },
    NotFound(NotFound),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotFound {
    /// The entry names no title or no artist: nothing to search for.
    NoName,
    /// Every provider answered, none has it.
    NoResult,
    /// Those that answered don't have it, but not all did: worth asking again soon.
    Partly,
    /// No provider could answer: worth asking again later.
    NoProvider,
}

fn offer(h: &RemoteHit) -> Offer<'_> {
    let song = matches!(h.target, RemoteRef::Track { kind: TrackKind::Song, .. });
    Offer {
        title: &h.title,
        artists: &h.artists,
        album: h.album.as_deref(),
        duration_ms: h.duration_ms,
        version: h.version,
        kind: if song { OfferKind::Song } else { OfferKind::Video },
    }
}

/// The verdict over the rows (playable ones; albums and artists are not asked for).
pub(super) fn judge(wanted: &Wanted<'_>, hits: &[RemoteHit]) -> Identified {
    let playable: Vec<&RemoteHit> =
        hits.iter().filter(|h| matches!(h.target, RemoteRef::Track { .. }) && !h.artists.is_empty()).collect();
    let offers: Vec<Offer<'_>> = playable.iter().map(|h| offer(h)).collect();
    let ranked = rank(wanted, &offers);
    // Without a length to compare, a same-titled other recording can't be told apart.
    let sure = ranked.iter().find(|(_, s)| s.pick(MatchProfile::Stream) == Pick::Take);
    match sure.filter(|_| wanted.duration_ms.is_some() || wanted.album.is_some()) {
        Some((i, _)) => Identified::Sure(Box::new(playable[*i].clone())),
        None if ranked.is_empty() => Identified::NotFound(NotFound::NoResult),
        None => Identified::Unsure {
            hits: ranked.iter().take(OFFERED).map(|(i, _)| playable[*i].clone()).collect(),
            partly: false,
        },
    }
}

/// What the providers have of a song, for its page.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Versions {
    /// The same title by the same artist (an upload counts when its title names them): studio, live,
    /// remix, whoever uploaded it. The wanted version first, then by length; covers last.
    pub hits: Vec<RemoteHit>,
    /// Providers that gave no answer: the list may lack theirs.
    pub silent: Vec<chorus_domain::stream::ProviderId>,
}

/// Rows of each provider looked through for versions.
const VERSION_ROWS: u8 = 20;

impl Discover {
    /// Every version the providers have of the song `wanted` names. Unlike [`Self::identify`] it
    /// doesn't choose, so a concert or a fan's upload is listed too.
    pub async fn versions(&self, wanted: &Wanted<'_>) -> Result<Versions> {
        let words = format!("{} {}", wanted.artist, wanted.title);
        let answer = self.search(&words, Kinds::TRACKS, VERSION_ROWS, DEADLINE).await?;
        let silent = answer.providers.iter().filter(|p| !matches!(p.status, SearchStatus::Ok { .. }));
        let silent = silent.map(|p| p.provider).collect();
        let offers: Vec<Offer<'_>> = answer.hits.iter().map(offer).collect();
        let hits = rank_versions(wanted, &offers).iter().map(|(i, _)| answer.hits[*i].clone()).collect();
        Ok(Versions { hits, silent })
    }

    pub async fn identify(&self, hints: &EntryHints) -> Result<Identified> {
        let named = |t: &Option<String>| t.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
        let (Some(title), Some(artist)) = (named(&hints.title), named(&hints.artist)) else {
            return Ok(Identified::NotFound(NotFound::NoName));
        };
        let answer = self.search(&format!("{artist} {title}"), Kinds::TRACKS, ROWS, DEADLINE).await?;
        let answered = answer.providers.iter().filter(|p| matches!(p.status, SearchStatus::Ok { .. })).count();
        if answered == 0 {
            return Ok(Identified::NotFound(NotFound::NoProvider));
        }
        let album = named(&hints.album);
        let wanted = Wanted {
            title: &title,
            artist: &artist,
            album: album.as_deref(),
            duration_ms: hints.duration_ms,
            origin: SongOrigin::Release,
        };
        Ok(match judge(&wanted, &answer.hits) {
            Identified::NotFound(NotFound::NoResult) if answered < answer.providers.len() => {
                Identified::NotFound(NotFound::Partly)
            }
            Identified::Unsure { hits, .. } => Identified::Unsure { hits, partly: answered < answer.providers.len() },
            found => found,
        })
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::title::RecordingVersion;

    use super::*;

    fn row(title: &str, artist: &str, ms: u64, version: RecordingVersion) -> RemoteHit {
        RemoteHit {
            target: RemoteRef::Track { stream: "ytmusic:4IJI6soiQhI".parse().unwrap(), kind: TrackKind::Song },
            title: title.into(),
            version,
            artists: vec![artist.into()],
            album: None,
            duration_ms: Some(ms),
            year: None,
            thumbnail: None,
            explicit: false,
            album_type: None,
            plays: None,
        }
    }

    const WANTED: Wanted<'static> = Wanted {
        title: "Karma Police",
        artist: "Radiohead",
        album: None,
        duration_ms: Some(264_000),
        origin: SongOrigin::Release,
    };

    /// Godspeed You! Black Emperor, 2026-12-14: not on YouTube Music, only uploads on YouTube.
    #[tokio::test]
    async fn versions_list_uploads_and_concerts_but_no_other_songs() {
        let video = |id: &str, title: &str, channel: &str, ms| RemoteHit {
            target: RemoteRef::Track { stream: format!("youtube:{id}").parse().unwrap(), kind: TrackKind::Video },
            version: chorus_domain::title::Title::parse(title).version(),
            ..row(title, channel, ms, RecordingVersion::Original)
        };
        let mut canned = super::super::Canned::ytmusic(&[]);
        canned.id = chorus_domain::stream::ProviderId::YouTube;
        canned.rows = vec![
            video("4IJI6soiQhI", "Godspeed You! Black Emperor - East Hastings", "some fan", 1_078_000),
            video("tIOBLlehkpA", "Godspeed You! Black Emperor - East Hastings (Live)", "another fan", 1_200_000),
            video("aaaaaaaaaaa", "Godspeed You! Black Emperor - East Hastings Street walk", "a third", 900_000),
        ];
        let d = Discover::new(vec![std::sync::Arc::new(canned)], None);
        let wanted = Wanted {
            title: "East Hastings",
            artist: "Godspeed You! Black Emperor",
            album: None,
            duration_ms: Some(1_078_000),
            origin: SongOrigin::Release,
        };
        let found = d.versions(&wanted).await.unwrap();
        let titles: Vec<&str> = found.hits.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles.len(), 2, "{titles:?}");
        assert!(titles[0].ends_with("East Hastings") && titles[1].ends_with("(Live)"), "{titles:?}");
    }

    #[test]
    fn title_artist_and_length_together_make_a_row_sure() {
        let live = row("Karma Police", "Radiohead", 301_000, RecordingVersion::Live);
        let right = row("Karma Police", "Radiohead", 263_500, RecordingVersion::Original);
        assert_eq!(judge(&WANTED, &[live.clone(), right.clone()]), Identified::Sure(Box::new(right.clone())));
        let cover = row("Karma Police", "The Cover Band", 264_000, RecordingVersion::Original);
        let Identified::Unsure { hits: offered, .. } = judge(&WANTED, &[cover, live]) else {
            panic!("neither is sure")
        };
        assert_eq!(offered.len(), 2);
        assert_eq!(judge(&WANTED, &[]), Identified::NotFound(NotFound::NoResult));
        // No length and no album in the entry: a person chooses.
        let vague = Wanted { duration_ms: None, ..WANTED };
        assert_eq!(
            judge(&vague, std::slice::from_ref(&right)),
            Identified::Unsure { hits: vec![right], partly: false }
        );
    }
}
