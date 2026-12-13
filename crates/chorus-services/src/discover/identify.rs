//! Which stream is the song a playlist entry (or a listen) names [G-318]: search the providers for
//! its artist and title, and judge every row by title, artist, length and version with the shared
//! matcher (`chorus_domain::stream_match`, streaming rules). A sure row is taken without asking;
//! the rest are offered for a person to choose from, the likeliest first.

use std::time::Duration;

use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::{RemoteRef, TrackKind};
use chorus_domain::stream_match::{MatchProfile, Offer, OfferKind, Pick, SongOrigin, Wanted, rank};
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
    /// Rows that may be it, the likeliest first.
    Unsure(Vec<RemoteHit>),
    NotFound(NotFound),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotFound {
    /// The entry names no title or no artist: nothing to search for.
    NoName,
    /// Every provider answered, none has it.
    NoResult,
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
        plays: h.plays,
    }
}

/// The verdict over the rows (playable ones; albums and artists are not asked for).
fn judge(wanted: &Wanted<'_>, hits: &[RemoteHit]) -> Identified {
    let playable: Vec<&RemoteHit> =
        hits.iter().filter(|h| matches!(h.target, RemoteRef::Track { .. }) && !h.artists.is_empty()).collect();
    let offers: Vec<Offer<'_>> = playable.iter().map(|h| offer(h)).collect();
    let ranked = rank(wanted, &offers);
    // Without a length to compare, a same-titled other recording can't be told apart.
    let sure = ranked.iter().find(|(_, s)| s.pick(MatchProfile::Stream) == Pick::Take);
    match sure.filter(|_| wanted.duration_ms.is_some() || wanted.album.is_some()) {
        Some((i, _)) => Identified::Sure(Box::new(playable[*i].clone())),
        None if ranked.is_empty() => Identified::NotFound(NotFound::NoResult),
        None => Identified::Unsure(ranked.iter().take(OFFERED).map(|(i, _)| playable[*i].clone()).collect()),
    }
}

impl Discover {
    pub async fn identify(&self, hints: &EntryHints) -> Result<Identified> {
        let named = |t: &Option<String>| t.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
        let (Some(title), Some(artist)) = (named(&hints.title), named(&hints.artist)) else {
            return Ok(Identified::NotFound(NotFound::NoName));
        };
        let answer = self.search(&format!("{artist} {title}"), Kinds::TRACKS, ROWS, DEADLINE).await?;
        if !answer.providers.iter().any(|p| matches!(p.status, SearchStatus::Ok { .. })) {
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
        Ok(judge(&wanted, &answer.hits))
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

    #[test]
    fn title_artist_and_length_together_make_a_row_sure() {
        let live = row("Karma Police", "Radiohead", 301_000, RecordingVersion::Live);
        let right = row("Karma Police", "Radiohead", 263_500, RecordingVersion::Original);
        assert_eq!(judge(&WANTED, &[live.clone(), right.clone()]), Identified::Sure(Box::new(right.clone())));
        let cover = row("Karma Police", "The Cover Band", 264_000, RecordingVersion::Original);
        let Identified::Unsure(offered) = judge(&WANTED, &[cover, live]) else { panic!("neither is sure") };
        assert_eq!(offered.len(), 2);
        assert_eq!(judge(&WANTED, &[]), Identified::NotFound(NotFound::NoResult));
        // No length and no album in the entry: a person chooses.
        let vague = Wanted { duration_ms: None, ..WANTED };
        assert_eq!(judge(&vague, std::slice::from_ref(&right)), Identified::Unsure(vec![right]));
    }
}
