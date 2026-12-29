//! Library search and the listen history routes (`/api/search`, `/api/listens/*`) as typed
//! [`Api`] calls: one's listens, deleting one, and fixing which recording a scrobbled text is
//! linked to (design/SCROBBLES.md §Links).

use chorus_domain::id::{ArtistUid, DeviceUid, ListenUid, RecordingUid};
use chorus_wire::connect::Remote;
use chorus_wire::library::SearchResult;
use chorus_wire::likes::ListenDeleted;
use chorus_wire::links::{LinkIn, LinkOut, ResolveOut, SuspectDto, UnlinkedDto, UnlinkedPage};
use chorus_wire::playlists::EntryFound;
use chorus_wire::plays::{
    HeardAlbum, HeardArtist, HeardSong, ListenDto, ListenRecap, ListenStats, NowOut, PlayedOut, SongPlays,
};
use chorus_wire::queue::PastQueueSongs;
use chorus_wire::romanise::{RomaniseIn, RomaniseOut};
use chorus_wire::song::SongIs;
use chorus_wire::wrapped::Wrapped;
use reqwest::Method;

use crate::api::{Api, Failure};

impl Api {
    /// Search artists, albums and tracks at once (prefixes of names and titles); `limit` per kind.
    pub async fn search(&self, q: &str, limit: Option<u32>) -> Result<SearchResult, Failure> {
        let mut query = vec![("q", q.to_owned())];
        query.extend(limit.map(|l| ("limit", l.to_string())));
        self.with_query::<(), _>(Method::GET, "api/search", &query, None).await
    }

    /// One's listens, newest first; the next page is `before` the last one's `at`.
    pub async fn listens(&self, before: Option<i64>, limit: Option<u32>) -> Result<Vec<ListenDto>, Failure> {
        self.listens_with("", before, limit).await
    }

    /// [`Self::listens`] whose title, artist or album has every one of `words` (none: all of them).
    pub async fn listens_with(
        &self,
        words: &str,
        before: Option<i64>,
        limit: Option<u32>,
    ) -> Result<Vec<ListenDto>, Failure> {
        let mut query = Vec::new();
        query.extend((!words.trim().is_empty()).then(|| ("q", words.trim().to_owned())));
        query.extend(before.map(|b| ("before", b.to_string())));
        query.extend(limit.map(|l| ("limit", l.to_string())));
        self.with_query::<(), _>(Method::GET, "api/listens", &query, None).await
    }

    /// What the user is playing now, on any client.
    pub async fn playing_now(&self) -> Result<NowOut, Failure> {
        self.get("api/listens/now").await
    }

    /// Press a button of an app of another API that plays now ([`crate::connect::ConnectView::apps`]).
    pub async fn steer_app(&self, device: DeviceUid, order: Remote) -> Result<(), Failure> {
        self.send_empty(Method::POST, &format!("api/apps/{device}/command"), Some(&order)).await
    }

    /// The queue goes on in an app of another API; what plays here or on another device is paused.
    pub async fn hand_app(&self, device: DeviceUid) -> Result<(), Failure> {
        self.send_empty::<()>(Method::POST, &format!("api/apps/{device}/hand"), None).await
    }

    /// What an app of another API plays, to go on with here. The app is paused, if it can be.
    pub async fn take_app(&self, device: DeviceUid) -> Result<PastQueueSongs, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/apps/{device}/take"), None).await
    }

    /// The albums one played [G-116]: the `most` played first, else the last ones; `days` back
    /// (all time without).
    pub async fn heard_albums(&self, most: bool, days: Option<u32>, limit: u32) -> Result<Vec<HeardAlbum>, Failure> {
        self.with_query::<(), _>(Method::GET, "api/listens/albums", &heard(most, days, limit), None).await
    }

    /// The songs one played, as [`Self::heard_albums`].
    pub async fn heard_songs(&self, most: bool, days: Option<u32>, limit: u32) -> Result<Vec<HeardSong>, Failure> {
        self.with_query::<(), _>(Method::GET, "api/listens/songs", &heard(most, days, limit), None).await
    }

    /// The songs of this artist one played most.
    pub async fn heard_songs_of(&self, artist: ArtistUid, limit: u32) -> Result<Vec<HeardSong>, Failure> {
        let mut query = heard(true, None, limit);
        query.push(("artist", artist.to_string()));
        self.with_query::<(), _>(Method::GET, "api/listens/songs", &query, None).await
    }

    /// How often one played this song, first and last.
    pub async fn song_played(&self, id: RecordingUid) -> Result<PlayedOut, Failure> {
        self.get(&format!("api/listens/songs/{id}")).await
    }

    /// How often one played any song of this artist, first and last.
    pub async fn artist_played(&self, id: ArtistUid) -> Result<PlayedOut, Failure> {
        self.get(&format!("api/listens/artists/{id}")).await
    }

    /// How often one played each song.
    pub async fn play_counts(&self) -> Result<Vec<SongPlays>, Failure> {
        self.get("api/listens/counts").await
    }

    /// The songs one skipped before they counted, the most often first: `plays` is how often.
    pub async fn skipped_songs(&self, days: Option<u32>, limit: u32) -> Result<Vec<HeardSong>, Failure> {
        let mut query = vec![("by", "skipped".to_owned()), ("limit", limit.to_string())];
        query.extend(days.map(|d| ("days", d.to_string())));
        self.with_query::<(), _>(Method::GET, "api/listens/songs", &query, None).await
    }

    /// The artists one played, as [`Self::heard_albums`]. `families`: bands that share a member count as one.
    pub async fn heard_artists(
        &self,
        most: bool,
        days: Option<u32>,
        limit: u32,
        families: bool,
    ) -> Result<Vec<HeardArtist>, Failure> {
        let mut query = heard(most, days, limit);
        if families {
            query.push(("families", "true".to_owned()));
        }
        self.with_query::<(), _>(Method::GET, "api/listens/artists", &query, None).await
    }

    /// What one's listens of the last `days` (all time without) add up to, on a clock so far
    /// ahead of UTC.
    pub async fn listen_stats(&self, days: Option<u32>, utc_offset_minutes: i32) -> Result<ListenStats, Failure> {
        let mut query = vec![("utc_offset_minutes", utc_offset_minutes.to_string())];
        query.extend(days.map(|d| ("days", d.to_string())));
        self.with_query::<(), _>(Method::GET, "api/listens/stats", &query, None).await
    }

    /// A year (or a month of it) of one's listening told back.
    pub async fn listen_recap(
        &self,
        year: u16,
        month: Option<u8>,
        utc_offset_minutes: i32,
        families: bool,
    ) -> Result<ListenRecap, Failure> {
        let mut query = vec![("year", year.to_string()), ("utc_offset_minutes", utc_offset_minutes.to_string())];
        query.extend(month.map(|m| ("month", m.to_string())));
        query.extend(families.then(|| ("families", "true".to_owned())));
        self.with_query::<(), _>(Method::GET, "api/listens/recap", &query, None).await
    }

    /// A year of one's listening as a story; `None` when too little was played. The clock is told for January and July.
    pub async fn wrapped(&self, year: u16, clock: (i32, i32)) -> Result<Option<Wrapped>, Failure> {
        let query = [
            ("year", year.to_string()),
            ("january_offset_minutes", clock.0.to_string()),
            ("july_offset_minutes", clock.1.to_string()),
        ];
        self.with_query::<(), _>(Method::GET, "api/wrapped", &query, None).await
    }

    /// Delete one of one's listens (and ask the services that have it to delete it too).
    pub async fn delete_listen(&self, id: ListenUid) -> Result<ListenDeleted, Failure> {
        self.send::<(), _>(Method::DELETE, &format!("api/listens/{id}"), None).await
    }

    /// One's scrobbled texts linked to no recording, most listened first.
    pub async fn unlinked(&self, limit: Option<u32>, offset: Option<u32>) -> Result<UnlinkedPage, Failure> {
        let mut query = Vec::new();
        query.extend(limit.map(|l| ("limit", l.to_string())));
        query.extend(offset.map(|o| ("offset", o.to_string())));
        self.with_query::<(), _>(Method::GET, "api/listens/unlinked", &query, None).await
    }

    /// Automatic links whose text doesn't read like their recording (scoring `below`), worst first.
    pub async fn suspicious(&self, below: Option<f64>, limit: Option<u32>) -> Result<Vec<SuspectDto>, Failure> {
        let mut query = Vec::new();
        query.extend(below.map(|b| ("below", b.to_string())));
        query.extend(limit.map(|l| ("limit", l.to_string())));
        self.with_query::<(), _>(Method::GET, "api/listens/suspicious", &query, None).await
    }

    /// Link a text (its key) to a recording by hand.
    pub async fn link_text(&self, key: &str, recording: RecordingUid) -> Result<LinkOut, Failure> {
        self.send(Method::PUT, &format!("api/listens/links/{key}"), Some(&LinkIn { recording })).await
    }

    /// Remove a text's link; `keep` (the server's default) stops the resolver linking it again.
    pub async fn unlink_text(&self, key: &str, keep: Option<bool>) -> Result<LinkOut, Failure> {
        let query: Vec<_> = keep.map(|k| ("keep", k.to_string())).into_iter().collect();
        self.with_query::<(), _>(Method::DELETE, &format!("api/listens/links/{key}"), &query, None).await
    }

    /// Texts in Latin letters, in order; `None` for one written in them already.
    pub async fn romanise(&self, texts: Vec<String>) -> Result<RomaniseOut, Failure> {
        self.send(Method::POST, "api/romanise", Some(&RomaniseIn { texts })).await
    }

    /// Find an unlinked text's song at the stream providers now; a sure one is kept.
    pub async fn find_listen(&self, key: &str) -> Result<EntryFound, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/listens/links/{key}/find"), None).await
    }

    /// Run the library resolver over one's unlinked texts now (and MusicBrainz, when on).
    pub async fn resolve_listens(&self) -> Result<ResolveOut, Failure> {
        self.send::<(), _>(Method::POST, "api/listens/resolve", None).await
    }
}

fn heard(most: bool, days: Option<u32>, limit: u32) -> Vec<(&'static str, String)> {
    let mut query = vec![("by", if most { "most" } else { "recent" }.to_owned()), ("limit", limit.to_string())];
    query.extend(days.map(|d| ("days", d.to_string())));
    query
}

/// "2026-12-11 · Burial — Archangel · imported · not linked" (dates are UTC, as the server keeps them).
pub fn listen_line(l: &ListenDto) -> String {
    let linked = match &l.song {
        _ if l.recording.is_some() => "",
        SongIs::Guess { .. } => " · a guess",
        _ => " · not linked",
    };
    format!("{} · {} \u{2014} {} · {}{linked}", l.at.date(), l.artist, l.title, l.origin.as_str())
}

/// "Burial — Archangel · 12 plays · last 2026-12-11".
pub fn heard_line(s: &HeardSong) -> String {
    let plays = crate::format::plural(usize::try_from(s.plays).unwrap_or(usize::MAX), "play");
    format!("{} \u{2014} {} · {plays} · last {}", s.track.artist, s.track.title, s.last_at.date())
}

/// "Burial — Archangel · 3 listens · last 2026-12-11", "(kept unlinked)" when a person said so.
pub fn unlinked_line(u: &UnlinkedDto) -> String {
    let kept = if u.kept_unlinked { " · kept unlinked" } else { "" };
    format!(
        "{} \u{2014} {} · {} · last {}{kept}",
        u.text.artist,
        u.text.title,
        crate::format::plural(usize::try_from(u.listens).unwrap_or(usize::MAX), "listen"),
        u.last_at.date()
    )
}

/// "Burial — Archangel → Burial — Archangel (Live) · 62 % · <why>".
pub fn suspect_line(s: &SuspectDto) -> String {
    format!(
        "{} \u{2014} {} \u{2192} {} \u{2014} {} · {:.0} % · {}",
        s.text.artist,
        s.text.title,
        s.recording_artist,
        s.recording_title,
        s.score * 100.0,
        s.why
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_domain::listen::OriginKind;
    use chorus_domain::time::UnixMs;

    #[test]
    fn a_listen_reads_as_when_what_and_whether_linked() {
        let l = ListenDto {
            id: "00000000-0000-7000-8000-000000000001".parse().unwrap(),
            at: UnixMs(1_765_000_000_000),
            artist: "Burial".into(),
            title: "Archangel".into(),
            release: None,
            origin: OriginKind::Imported,
            recording: None,
            key: "k".into(),
            deliveries: Vec::new(),
            song: chorus_wire::song::SongIs::default(),
            device: None,
            ended: None,
            heard_ms: None,
            played_from: None,
            page: None,
            service: None,
        };
        assert_eq!(listen_line(&l), "2025-12-06 · Burial \u{2014} Archangel · imported · not linked");
    }
}
