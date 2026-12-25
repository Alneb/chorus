//! Discovery for clients (docs/design/DISCOVERY.md §15): searching the stream providers through
//! the server and turning the answer into rows a client draws as is. Phase B1: provider rows
//! only (B5 merges owned results in). A song row carries a signed `hit`: [`Api::materialise`]
//! turns it into a track to play, love or playlist.
//!
//! The server makes every provider call; this module only asks chorusd (online only: offline,
//! discovery has nothing to show, and says so).

use chorus_domain::entity::Artist;
use chorus_domain::id::{ArtistUid, Mbid};
use chorus_domain::stream::ExtractorHealth;
use chorus_domain::stream::{ProviderId, RemoteKind};
use chorus_domain::title::RecordingVersion;
use chorus_wire::discover::{
    DiscoverHome, DiscoverSearch, FitsDto, ProviderSearchStatus, ProviderStateKind, ProvidersStatus, RemoteHitDto,
    ReviewerDto, SearchOutcome, Shelf, SuggestedAlbumDto, SuggestedArtistDto,
};
use chorus_wire::library::TrackDto;
use chorus_wire::whole::{FullTrackDto, PlayWithDto};

use crate::api::{Api, Failure};
use crate::format::clock;
use crate::whole::{Does, FullRow, Place};

/// Rows per provider and kind a client asks for.
pub const LIMIT: u8 = 20;
/// How long the server waits for slow providers before answering. Longer than its 1.5 s
/// default, so a cold extractor (a few seconds to start) still answers the first search.
pub const WAIT_MS: u32 = 4000;

/// One row, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What to send to play or keep it; `None` for albums and artists.
    pub hit: Option<String>,
    /// `YTM`, `YT`, `SC`, `BC`.
    pub badge: &'static str,
    pub kind: RemoteKind,
    pub title: String,
    /// Artists joined with ", " (an album row: its artists; an artist row: empty).
    pub artists: String,
    pub album: Option<String>,
    /// `m:ss`, when known.
    pub duration: Option<String>,
    pub duration_ms: Option<u64>,
    /// The version word when it isn't the original ("live", "remix"…).
    pub version: Option<&'static str>,
    pub provider: ProviderId,
    pub provider_ref: String,
}

impl Row {
    pub fn of(h: &RemoteHitDto) -> Self {
        Self {
            hit: h.hit.clone(),
            badge: h.badge(),
            kind: h.kind,
            title: h.title.clone(),
            artists: h.artists.join(", "),
            album: h.album.clone(),
            duration: h.duration_ms.map(clock),
            duration_ms: h.duration_ms,
            version: (!matches!(h.version, RecordingVersion::Original | RecordingVersion::Unknown))
                .then(|| h.version.as_str()),
            provider: h.provider,
            provider_ref: h.provider_ref.clone(),
        }
    }
}

/// A search's rows and one line about the providers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub query: String,
    pub rows: Vec<Row>,
    /// "YouTube Music 20 · YouTube late": how each provider did.
    pub providers: String,
    /// Whether some provider was late: asking again soon may add rows.
    pub incomplete: bool,
}

/// Why a provider gave nothing, as a sentence: the server's words name whose trouble it is.
pub fn trouble(p: &ProviderSearchStatus) -> Option<String> {
    if matches!(p.outcome, SearchOutcome::Ok | SearchOutcome::Late) {
        return None;
    }
    let said = p.message.clone().unwrap_or_else(|| format!("{} didn’t answer", p.provider.display_name()));
    let mut letters = said.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).chain(['.']).collect())
}

/// One provider's part of the status line.
fn status(p: &ProviderSearchStatus) -> String {
    let name = p.provider.display_name();
    if let Some(why) = trouble(p) {
        return why.trim_end_matches('.').to_owned();
    }
    match p.outcome {
        SearchOutcome::Ok => format!("{name} {}", p.hits),
        SearchOutcome::Late => format!("{name} late"),
        SearchOutcome::Paused => format!("{name} paused"),
        SearchOutcome::Failed => format!("{name} failed"),
    }
}

impl Answer {
    pub fn of(s: &DiscoverSearch) -> Self {
        Self {
            query: s.query.clone(),
            rows: s.hits.iter().map(Row::of).collect(),
            providers: if s.providers.is_empty() {
                "no stream providers on this server".to_owned()
            } else {
                s.providers.iter().map(status).collect::<Vec<_>>().join(" · ")
            },
            incomplete: s.providers.iter().any(|p| p.outcome == SearchOutcome::Late),
        }
    }
}

/// Search the stream providers (through the server) and shape the answer for drawing.
pub async fn search(api: &Api, query: &str) -> Result<Answer, Failure> {
    let s = api.discover_search(query, LIMIT, WAIT_MS, None).await?;
    Ok(Answer::of(&s))
}

/// One line of the Discover home, ready to draw.
#[derive(Debug, Clone, PartialEq)]
pub enum HomeRow {
    Shelf(&'static str),
    /// An artist to try; `id` when the library has them.
    Artist {
        name: String,
        mbid: Mbid<Artist>,
        id: Option<ArtistUid>,
        why: String,
    },
    Song {
        track: Box<TrackDto>,
        why: String,
    },
    /// An album or song from outside the library: it opens or plays like a full page's row.
    Listed(FullRow),
}

impl HomeRow {
    /// Whether a cursor has anything to do on it.
    pub const fn is_thing(&self) -> bool {
        !matches!(self, Self::Shelf(_))
    }
}

/// The home's shelves as rows, each shelf under its name.
pub fn home_rows(home: DiscoverHome) -> Vec<HomeRow> {
    let mut rows = Vec::new();
    for shelf in home.shelves {
        match shelf {
            Shelf::ArtistsForYou { artists } => {
                rows.push(HomeRow::Shelf("Artists for you"));
                rows.extend(artists.into_iter().map(|s| HomeRow::Artist {
                    why: why(&s),
                    name: s.artist.name,
                    mbid: s.artist.mbid,
                    id: s.artist.id,
                }));
            }
            Shelf::NewReleases { albums } => {
                rows.push(HomeRow::Shelf("New releases"));
                rows.extend(albums.into_iter().map(|a| album_row(a, 10)));
            }
            Shelf::AlbumsForYou { albums } => {
                rows.push(HomeRow::Shelf("Albums you don't have"));
                rows.extend(albums.into_iter().map(|a| album_row(a, 4)));
            }
            Shelf::SongsForYou { songs } => {
                rows.push(HomeRow::Shelf("Songs to try"));
                rows.extend(songs.into_iter().map(|s| {
                    HomeRow::Listed(FullRow {
                        title: s.title,
                        more: s.artists.join(", "),
                        here: matches!(s.play, PlayWithDto::Ours { .. }),
                        does: Does::Play(s.play),
                    })
                }));
            }
            Shelf::Rediscover { songs } => {
                rows.push(HomeRow::Shelf("Not heard for long"));
                rows.extend(songs.into_iter().map(|h| HomeRow::Song {
                    why: format!("{} plays, the last on {}", h.plays, h.last_at.date()),
                    track: Box::new(h.track),
                }));
            }
            // The terminal app gets no new shelves (docs/design/CAPABILITIES.md).
            Shelf::ComingReleases { .. } | Shelf::Praised { .. } | Shelf::Unknown => {}
        }
    }
    rows
}

/// Under a praised album: its artist, who praises it, and why it is there for this user.
pub fn praise_line(a: &SuggestedAlbumDto) -> String {
    let mut says = vec![a.artist.clone()];
    says.extend(a.praise.iter().map(|p| p.by.clone()));
    says.extend(match &a.fits {
        Some(FitsDto::Artist) => Some("you play them".to_owned()),
        Some(FitsDto::Near { name }) => Some(format!("near {name}")),
        Some(FitsDto::Genre { name }) => Some(name.clone()),
        Some(FitsDto::Unknown) | None => None,
    });
    says.join(" · ")
}

/// Why no album is praised by the magazines the user chose; `None`: they chose none.
pub fn no_praise(all: &[ReviewerDto]) -> Option<String> {
    let mine: Vec<_> = all.iter().filter(|r| r.chosen).collect();
    if mine.is_empty() {
        return None;
    }
    let silent: Vec<_> = mine.iter().filter_map(|r| r.trouble.as_deref()).collect();
    Some(if !silent.is_empty() {
        format!("{}. Chorus asks again within two hours.", silent.join(". "))
    } else if mine.iter().any(|r| !r.asked) {
        "Chorus is reading their reviews. The albums appear here in some minutes.".to_owned()
    } else {
        "They praised nothing these two months that fits what you play and isn’t here already.".to_owned()
    })
}

/// An album from outside with as much of its date as `date` characters say: 4 for the year, 10 for the day.
fn album_row(a: SuggestedAlbumDto, date: usize) -> HomeRow {
    let when = a.date.as_deref().map(|d| format!(" · {}", d.get(..date).unwrap_or(d)));
    HomeRow::Listed(FullRow {
        title: a.title,
        more: format!("{}{}", a.artist, when.unwrap_or_default()),
        here: false,
        does: Does::Open(Place::Album(a.at)),
    })
}

/// "because you play Burial": why a song to try is there. By the same artist, their other song is named.
pub fn why_song(s: &FullTrackDto) -> Option<String> {
    let b = s.because.as_ref()?;
    let same = s.artists.iter().any(|a| a.to_lowercase() == b.artist.to_lowercase());
    Some(format!("because you play {}", if same { &b.title } else { &b.artist }))
}

/// "people who play Burial, Four Tet and Kode9 play them too", when what people play named them; a band's member or
/// somebody on the same songs comes "because you listen to Burial".
pub fn why(s: &SuggestedArtistDto) -> String {
    let names: Vec<&str> = s.because.iter().map(|a| a.name.as_str()).collect();
    let names = match names.split_last() {
        None => return String::new(),
        Some((one, [])) => (*one).to_owned(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
    };
    if s.sources.iter().any(|by| by == "listenbrainz" || by == "music_map") {
        format!("people who play {names} play them too")
    } else {
        format!("because you listen to {names}")
    }
}

/// The Discover home from the server, as rows.
pub async fn home(api: &Api) -> Result<Vec<HomeRow>, Failure> {
    Ok(home_rows(api.discover_home().await?))
}

/// The providers' health as one line: "YouTube Music ok · YouTube paused · extractor ok
/// (yt-dlp 2026.12.06, bwrap)".
pub fn providers_line(p: &ProvidersStatus) -> String {
    if p.providers.is_empty() {
        return "no stream providers on this server".to_owned();
    }
    let mut parts: Vec<String> = p
        .providers
        .iter()
        .map(|s| {
            let state = match s.state {
                ProviderStateKind::Ok => "ok",
                ProviderStateKind::Degraded => "degraded",
                ProviderStateKind::Paused => "paused",
                ProviderStateKind::Broken => "broken",
            };
            format!("{} {state}", s.provider.display_name())
        })
        .collect();
    if let Some(x) = &p.extractor {
        let version = x.versions.as_ref().and_then(|v| v.yt_dlp.clone()).map(|v| format!("yt-dlp {v}, "));
        let health = match &x.health {
            ExtractorHealth::Ok => "ok",
            ExtractorHealth::Degraded { .. } => "degraded",
            ExtractorHealth::Broken { .. } => "broken",
        };
        parts.push(format!("extractor {health} ({}{})", version.unwrap_or_default(), x.sandbox));
    }
    parts.join(" · ")
}

/// The providers' health line, from the server.
pub async fn providers(api: &Api) -> Result<String, Failure> {
    Ok(providers_line(&api.discover_providers().await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_wire::discover::RemoteHitDto;

    #[test]
    fn a_shelf_without_praise_says_why() {
        let one = |chosen: bool, asked: bool, trouble: Option<&str>| ReviewerDto {
            id: "nme".into(),
            name: "NME".into(),
            about: String::new(),
            chosen,
            asked,
            trouble: trouble.map(Into::into),
        };
        assert_eq!(no_praise(&[one(false, true, None)]), None, "nobody was chosen");
        assert!(no_praise(&[one(true, false, None)]).unwrap().contains("is reading"));
        assert!(no_praise(&[one(true, true, None)]).unwrap().contains("praised nothing"));
        let album = |fits: serde_json::Value| -> SuggestedAlbumDto {
            let by = serde_json::json!([{"by": "NME", "url": "https://x"}, {"by": "Uncut", "url": "https://y"}]);
            let album =
                serde_json::json!({"at": "x", "title": "Untrue", "artist": "Burial", "praise": by, "fits": fits});
            serde_json::from_value(album).unwrap()
        };
        let near = album(serde_json::json!({"kind": "near", "name": "Kode9"}));
        assert_eq!(praise_line(&near), "Burial · NME · Uncut · near Kode9");
        assert_eq!(praise_line(&album(serde_json::json!({"kind": "later"}))), "Burial · NME · Uncut");
        let silent = no_praise(&[one(true, true, Some("NME doesn't answer")), one(true, true, None)]).unwrap();
        assert_eq!(silent, "NME doesn't answer. Chorus asks again within two hours.");
    }

    #[test]
    fn a_song_to_try_names_the_artist_or_their_other_song() {
        let song = |because: serde_json::Value| -> FullTrackDto {
            serde_json::from_value(serde_json::json!({
                "title": "Stinkfist", "artists": ["Tool"], "because": because,
                "play": {"kind": "find", "id": "x"},
            }))
            .unwrap()
        };
        let why = |title: &str, artist: &str| why_song(&song(serde_json::json!({"title": title, "artist": artist})));
        assert_eq!(why("The Pot", "TOOL").as_deref(), Some("because you play The Pot"));
        assert_eq!(why("Chop Suey!", "System of a Down").as_deref(), Some("because you play System of a Down"));
        assert_eq!(why_song(&song(serde_json::Value::Null)), None);
    }

    #[test]
    fn the_home_says_why_and_skips_a_shelf_it_does_not_know() {
        let home: DiscoverHome = serde_json::from_value(serde_json::json!({ "shelves": [
            { "kind": "from_the_future", "things": [1] },
            { "kind": "artists_for_you", "artists": [{
                "artist": { "mbid": "9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6", "name": "Kode9" },
                "because": [
                    { "mbid": "69d9c5ba-7bba-4cb7-ab32-8ccc48ad4f97", "name": "Burial" },
                    { "mbid": "664c3e0e-42d8-48c1-b209-1efca19c0325", "name": "Four Tet" },
                ],
            }] },
        ] }))
        .unwrap();
        let rows = home_rows(home);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0], HomeRow::Shelf("Artists for you"));
        let one = serde_json::json!({
            "artist": { "mbid": "9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6", "name": "Kode9" },
            "because": [{ "mbid": "69d9c5ba-7bba-4cb7-ab32-8ccc48ad4f97", "name": "Burial" }],
            "sources": ["music_map", "musicbrainz"],
        });
        assert_eq!(why(&serde_json::from_value(one).unwrap()), "people who play Burial play them too");
        assert!(
            matches!(&rows[1], HomeRow::Artist { name, why, id: None, .. }
                if name == "Kode9" && why == "because you listen to Burial and Four Tet"),
            "{rows:?}"
        );
        assert!(!rows[0].is_thing() && rows[1].is_thing());
    }

    #[test]
    fn albums_open_and_songs_from_outside_are_looked_for() {
        let home: DiscoverHome = serde_json::from_value(serde_json::json!({ "shelves": [
            { "kind": "new_releases", "albums": [{
                "at": "musicbrainz:2", "title": "Dreamfear", "artist": "Burial", "date": "2026-12-20", "tracks": null, "cover_url": null,
            }] },
            { "kind": "albums_for_you", "albums": [{
                "at": "musicbrainz:1", "title": "Untrue", "artist": "Burial", "date": "2007-11-05", "tracks": 13, "cover_url": null,
            }] },
            { "kind": "songs_for_you", "songs": [{
                "disc": null, "number": null, "title": "Raver", "artists": ["Burial"], "duration_ms": 299_000,
                "play": { "kind": "find", "id": "signed" },
            }] },
        ] }))
        .unwrap();
        let rows = home_rows(home);
        assert!(matches!(&rows[1], HomeRow::Listed(r) if r.more == "Burial · 2026-12-20"), "{rows:?}");
        assert!(
            matches!(&rows[3], HomeRow::Listed(r) if r.more == "Burial · 2007"
                && r.does == Does::Open(Place::Album("musicbrainz:1".into()))),
            "{rows:?}"
        );
        assert!(
            matches!(&rows[5], HomeRow::Listed(r) if r.does == Does::Play(PlayWithDto::Find { id: "signed".into() })),
            "{rows:?}"
        );
    }

    #[test]
    fn rows_and_the_status_line() {
        let hit = RemoteHitDto {
            hit: None,
            provider: ProviderId::YtMusic,
            kind: RemoteKind::Song,
            provider_ref: "4IJI6soiQhI".into(),
            title: "Karma Police (Live)".into(),
            artists: vec!["Radiohead".into(), "Someone".into()],
            album: Some("OK Computer".into()),
            duration_ms: Some(264_000),
            year: None,
            cover_url: None,
            explicit: false,
            version: RecordingVersion::Live,
            album_type: None,
            web_url: None,
            also: Vec::new(),
        };
        let s = DiscoverSearch {
            query: "karma".into(),
            hits: vec![hit],
            providers: vec![
                ProviderSearchStatus {
                    provider: ProviderId::YtMusic,
                    outcome: SearchOutcome::Ok,
                    hits: 1,
                    took_ms: Some(300),
                    message: None,
                    retry_at: None,
                },
                ProviderSearchStatus {
                    provider: ProviderId::YouTube,
                    outcome: SearchOutcome::Late,
                    hits: 0,
                    took_ms: None,
                    message: None,
                    retry_at: None,
                },
            ],
        };
        let a = Answer::of(&s);
        assert_eq!(a.rows[0].badge, "YTM");
        assert_eq!(a.rows[0].artists, "Radiohead, Someone");
        assert_eq!(a.rows[0].duration.as_deref(), Some("4:24"));
        assert_eq!(a.rows[0].version, Some("live"));
        assert_eq!(a.providers, "YouTube Music 1 · YouTube late");
        assert!(a.incomplete);
    }
}
