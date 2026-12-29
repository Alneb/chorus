//! Search hits as things to act on (DISCOVERY.md §6). A hit is stateless: its id is a signed
//! token holding what the provider said, so nothing is stored for a hit nobody touches and a
//! client can't make the server add songs it never found. Playing, loving or playlisting one
//! sends the id back, and [`Library::materialise`](crate::library::Library::materialise) gives it
//! rows (chorus-store `remote.rs`).

use std::time::Duration;

use chorus_auth::{ServerKey, open_token, sign_token};
use chorus_domain::id::Isrc;
use chorus_domain::stream::{RemoteRef, StreamRef, TrackKind};
use chorus_domain::stream_match::{Aliases, Poster, kind_of, poster_of};
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_domain::title::album_key;
use chorus_domain::upload::{as_wanted, as_written, of_topic, one_spaced, tidied, unposted};
use chorus_providers::stream::RemoteHit;
use chorus_providers::stream::cover::CoverUrl;
use chorus_store::{Materialised, NewStream, Store, StreamSays, TagArtist, TrackPlace};
use serde::{Deserialize, Serialize};
use tracing::info;

use super::Discover;
use crate::error::{Result, ServiceError};

/// How long a hit can be acted on (a search left open overnight still works).
pub const HIT_TTL: Duration = Duration::from_secs(24 * 3600);
const PURPOSE: &str = "remote-hit";

/// What a hit id says. Short names: it is sent with every row of a search.
#[derive(Debug, Serialize, Deserialize)]
struct Claims {
    /// `provider:key`.
    s: String,
    k: TrackKind,
    t: String,
    a: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    l: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    d: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    y: Option<i32>,
    /// The picture's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    p: Option<String>,
    /// Disc and number on the album.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    c: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    n: Option<u32>,
    /// The title and the artists are the song's own, not an upload's text and its channel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    o: bool,
    /// The artists' pages, one for each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    g: Vec<String>,
    /// The page of the album the service has it on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    m: Option<String>,
    /// The ISRC the service tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    r: Option<Isrc>,
    /// The service marks it as explicit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    e: bool,
    /// An upload's own text and channel, where `t` and `a` are the song's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    u: Option<(String, String)>,
    /// Issued at (Unix ms).
    i: i64,
}

/// The signed id of a playable row; `None` for albums and artists, which are opened, not played.
pub fn sign_hit(key: &ServerKey, h: &RemoteHit, now: UnixMs) -> Option<String> {
    sign_listed(key, h, &Listing::default(), now)
}

/// [`sign_hit`] for a row found for the song `title` by `artist`: an upload's text is read as that
/// song, whichever way round it is written ([`chorus_domain::upload`]).
pub(crate) fn sign_found(key: &ServerKey, h: &RemoteHit, wanted: Wished<'_>, now: UnixMs) -> Option<String> {
    let mut claims = claims_of(h, &Listing::default(), now)?;
    claims.u = said(&claims);
    let (title, artists) = names(claims.k, claims.t, claims.a, Some(wanted));
    (claims.t, claims.a, claims.o) = (title, artists, true);
    Some(sign_token(key, PURPOSE, &serde_json::to_vec(&claims).ok()?))
}

/// The song somebody looked for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wished<'a> {
    pub title: &'a str,
    pub artist: &'a str,
}

/// Where an album's page lists a song. A row taken for it belongs there, whatever album its provider
/// files it under.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Listing {
    pub album: Option<String>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
}

/// [`sign_hit`] for a row on an album's page.
pub fn sign_listed(key: &ServerKey, h: &RemoteHit, at: &Listing, now: UnixMs) -> Option<String> {
    let claims = claims_of(h, at, now)?;
    Some(sign_token(key, PURPOSE, &serde_json::to_vec(&claims).ok()?))
}

/// What a song row's id holds; `None` for albums and artists.
fn claims_of(h: &RemoteHit, at: &Listing, now: UnixMs) -> Option<Claims> {
    let RemoteRef::Track { stream, kind } = &h.target else { return None };
    let of_its_album = at.album.as_deref().is_none_or(|l| h.album.as_deref().is_some_and(|a| same_album(a, l)));
    Some(Claims {
        s: stream.to_string(),
        k: *kind,
        t: h.title.clone(),
        a: h.artists.clone(),
        l: at.album.clone().or_else(|| h.album.clone()),
        d: h.duration_ms,
        // Of its own album, which may not be the one that lists it.
        y: h.year.filter(|_| of_its_album),
        p: h.thumbnail.clone(),
        c: at.disc,
        n: at.number,
        o: false,
        g: h.pages.clone(),
        // As the year: of its own album.
        m: h.album_page.clone().filter(|_| of_its_album),
        r: h.isrc.clone(),
        e: h.explicit,
        u: None,
        i: now.0,
    })
}

fn same_album(a: &str, b: &str) -> bool {
    album_key(a) == album_key(b)
}

/// Song rows as the database keeps them (a best guess's alternatives): what their ids hold,
/// unsigned, so each read signs them afresh (an id lives [`HIT_TTL`], a guess until somebody
/// answers). Albums and artists are left out.
pub fn keep_hits(hits: &[RemoteHit]) -> String {
    let kept: Vec<Claims> = hits.iter().filter_map(|h| claims_of(h, &Listing::default(), UnixMs(0))).collect();
    serde_json::to_string(&kept).unwrap_or_else(|_| "[]".to_owned())
}

/// The rows [`keep_hits`] kept, in order; one this version can't read is left out.
pub fn kept_hits(json: &str) -> Vec<RemoteHit> {
    let kept: Vec<Claims> = serde_json::from_str(json).unwrap_or_default();
    kept.into_iter()
        .filter_map(|c| {
            let stream = stream_of(&c).ok()?;
            Some(RemoteHit {
                target: RemoteRef::Track { stream, kind: c.k },
                version: chorus_domain::title::Title::parse(&c.t).version(),
                title: c.t,
                artists: c.a,
                album: c.l,
                duration_ms: c.d,
                year: c.y,
                thumbnail: c.p,
                explicit: c.e,
                isrc: c.r,
                album_type: None,
                plays: None,
                pages: c.g,
                album_page: c.m,
            })
        })
        .collect()
}

/// What a hit id stands for, when this server signed it less than [`HIT_TTL`] ago.
pub fn open_hit(key: &ServerKey, id: &str, now: UnixMs) -> Result<NewStream> {
    let claims = claims(key, id, now)?;
    let stream = stream_of(&claims)?;
    let (title, artists) = if claims.o { (claims.t, claims.a) } else { names(claims.k, claims.t, claims.a, None) };
    Ok(NewStream {
        stream,
        title,
        artists: credit(&artists),
        album: claims.l,
        year: claims.y,
        duration: claims.d.map(DurationMs),
        place: TrackPlace { disc: claims.c, number: claims.n },
        explicit: claims.e,
    })
}

/// The artists a hit names, each with its page.
fn artist_pages(key: &ServerKey, id: &str, now: UnixMs) -> Result<Vec<(String, String)>> {
    let Claims { k, a, g, .. } = claims(key, id, now)?;
    // A page is of an artist only beside a song, and only when it is clear whose it is.
    let clear = k == TrackKind::Song && a.len() == g.len();
    Ok(if clear { a.into_iter().zip(g).collect() } else { Vec::new() })
}

/// What the service of a hit tells of its song and album.
pub(crate) fn hit_says(key: &ServerKey, id: &str, now: UnixMs) -> Option<StreamSays> {
    let claims = claims(key, id, now).ok()?;
    let stream = stream_of(&claims).ok()?;
    // An upload's text is no title.
    let title = (claims.k == TrackKind::Song).then_some(claims.t);
    Some(StreamSays { stream, isrc: claims.r, title, album: claims.l, year: claims.y, album_page: claims.m })
}

/// What an upload is called at its service, and its channel.
fn said(claims: &Claims) -> Option<(String, String)> {
    (claims.k != TrackKind::Song).then(|| (claims.t.clone(), claims.a.first().cloned().unwrap_or_default()))
}

/// Who put a hit's stream there, for a song by `artists`, and what an upload is called.
fn posted(claims: &Claims, stream: &StreamRef, artists: &[TagArtist]) -> (Poster, Option<(String, String)>) {
    let kind = kind_of(stream.provider(), claims.k, !claims.g.is_empty());
    let said = claims.u.clone().or_else(|| said(claims));
    let channel: Vec<String> = said.iter().map(|s| s.1.clone()).collect();
    let artist: String = artists.iter().flat_map(|a| [a.name.as_str(), a.join.as_str()]).collect();
    (poster_of(kind, &channel, &artist, &Aliases::default()), said)
}

/// The picture a hit came with.
pub fn hit_cover(key: &ServerKey, id: &str, now: UnixMs) -> Option<CoverUrl> {
    let claims = claims(key, id, now).ok()?;
    CoverUrl::parse(claims.p.as_deref()?, stream_of(&claims).ok()?.provider())
}

fn stream_of(claims: &Claims) -> Result<StreamRef> {
    claims.s.parse().map_err(|_| ServiceError::Refused("not a stream".into()))
}

fn claims(key: &ServerKey, id: &str, now: UnixMs) -> Result<Claims> {
    let claims: Claims = open_token(key, PURPOSE, id)
        .and_then(|p| serde_json::from_slice(&p).ok())
        .ok_or_else(|| ServiceError::Refused("not a search hit of this server".into()))?;
    let age = u64::try_from(now.0.saturating_sub(claims.i)).unwrap_or(0);
    if u128::from(age) >= HIT_TTL.as_millis() {
        return Err(ServiceError::Refused("the search hit has expired: search again".into()));
    }
    Ok(claims)
}

/// The song's title and artists. A song row's are the label's. A video's or upload's "artist" is
/// the channel (the owner's rule: a channel is no artist alias), and its text often names both.
pub(crate) fn names(
    kind: TrackKind,
    title: String,
    artists: Vec<String>,
    wanted: Option<Wished<'_>>,
) -> (String, Vec<String>) {
    if kind == TrackKind::Song {
        return (title, artists);
    }
    // "(Official Video)" is about the upload; the row it came from keeps its text (`keep_hits`).
    let title = unposted(&title);
    // The channel YouTube makes for an artist's records: the text is the song's title and nothing else.
    if let [channel] = &artists[..]
        && let Some(artist) = of_topic(channel)
    {
        return (tidied(&title), vec![artist.to_owned()]);
    }
    match wanted
        .and_then(|w| as_wanted(&title, w.title, w.artist))
        .or_else(|| as_written(&title, &artists, wanted.map(|w| (w.title, w.artist))))
    {
        Some(named) => (tidied(&named.title), vec![one_spaced(&named.artist)]),
        None => (tidied(&title), artists),
    }
}

pub(crate) fn credit(names: &[String]) -> Vec<TagArtist> {
    let names: Vec<&str> = names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()).collect();
    let last = names.len().saturating_sub(1);
    names
        .iter()
        .enumerate()
        .map(|(i, n)| TagArtist {
            name: (*n).to_owned(),
            join: if i == last { String::new() } else { ", ".to_owned() },
            mbid: None,
        })
        .collect()
}

impl Discover {
    /// Give a hit its place in the library. Idempotent: the same hit is the same copy. It is not
    /// resolved here: most are placed by look-ups nobody plays (`Library::materialise` resolves). `known`: the song it
    /// was found for, which then plays it.
    pub(crate) async fn materialise(
        &self,
        store: &Store,
        key: &ServerKey,
        hit: &str,
        now: UnixMs,
        known: Option<chorus_domain::id::RecordingId>,
    ) -> Result<Materialised> {
        let new = open_hit(key, hit, now)?;
        if new.artists.is_empty() {
            return Err(ServiceError::Refused("the search hit names no artist".into()));
        }
        let pages = artist_pages(key, hit, now)?;
        let says = hit_says(key, hit, now);
        let (poster, said) = posted(&claims(key, hit, now)?, &new.stream, &new.artists);
        let done = crate::services::write(store, async |tx| {
            // Before, so that an artist known by another name is found; after, for one who is new.
            tx.know_artist_pages(&pages).await?;
            let done = match known {
                Some(song) => tx.stream_known(&new, song).await?,
                None => tx.materialise_stream(&new).await?,
            };
            tx.know_artist_pages(&pages).await?;
            let said = said.as_ref().map(|(title, channel)| (title.as_str(), channel.as_str()));
            tx.keep_poster(&new.stream, poster, said).await?;
            if let Some(says) = &says {
                tx.keep_stream_says(says).await?;
            }
            Ok(done)
        })
        .await?;
        info!(stream = %new.stream, placed = ?done.placed, "search hit materialised");
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::title::RecordingVersion;

    use super::*;

    fn hit(kind: TrackKind, title: &str, artist: &str) -> RemoteHit {
        RemoteHit {
            target: RemoteRef::Track { stream: "youtube:4IJI6soiQhI".parse().unwrap(), kind },
            title: title.into(),
            version: RecordingVersion::Original,
            artists: vec![artist.into(), "Someone".into()],
            album: Some("OK Computer".into()),
            duration_ms: Some(264_000),
            year: Some(1997),
            thumbnail: None,
            explicit: false,
            isrc: None,
            album_type: None,
            plays: None,
            pages: Vec::new(),
            album_page: None,
        }
    }

    #[test]
    fn a_hit_id_comes_back_as_it_was_signed_and_only_then() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let other = ServerKey::load_or_create(&dir.path().join("b")).unwrap();
        let t0 = UnixMs(1_700_000_000_000);
        let id = sign_hit(&key, &hit(TrackKind::Song, "Karma Police", "Radiohead"), t0).unwrap();
        let s = open_hit(&key, &id, UnixMs(t0.0 + 3_600_000)).unwrap();
        assert_eq!((s.title.as_str(), s.album.as_deref(), s.year), ("Karma Police", Some("OK Computer"), Some(1997)));
        assert_eq!(s.stream.to_string(), "youtube:4IJI6soiQhI");
        assert_eq!(
            s.artists.iter().flat_map(|a| [a.name.as_str(), a.join.as_str()]).collect::<String>(),
            "Radiohead, Someone"
        );

        assert!(open_hit(&other, &id, t0).is_err(), "another server's");
        assert!(open_hit(&key, &id, UnixMs(t0.0 + 25 * 3_600_000)).is_err(), "expired");
        let mut forged = id.clone().into_bytes();
        forged[5] = if forged[5] == b'A' { b'B' } else { b'A' };
        assert!(open_hit(&key, &String::from_utf8(forged).unwrap(), t0).is_err(), "changed");
        assert!(open_hit(&key, "", t0).is_err() && open_hit(&key, "a.b", t0).is_err());
    }

    #[test]
    fn kept_rows_come_back_as_they_were_and_sign_again() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let mut live = hit(TrackKind::Song, "Karma Police (Live)", "Radiohead");
        live.version = RecordingVersion::Live;
        live.thumbnail = Some("https://i.ytimg.com/vi/x/hq.jpg".into());
        live.isrc = Some(Isrc::parse("GBAYE9700096").unwrap());
        let album = RemoteHit {
            target: RemoteRef::Album(
                chorus_domain::stream::AlbumRef::parse(chorus_domain::stream::ProviderId::YtMusic, "MPREb_x").unwrap(),
            ),
            ..hit(TrackKind::Song, "OK Computer", "Radiohead")
        };
        let rows = [hit(TrackKind::Song, "Karma Police", "Radiohead"), album, live.clone()];
        let back = kept_hits(&keep_hits(&rows));
        assert_eq!(back.len(), 2, "albums are not kept: {back:?}");
        assert_eq!(back[0], rows[0]);
        assert_eq!(back[1], live, "the version is read again from the title");
        // A month later, the kept row still plays: it is signed again.
        let later = UnixMs(1_800_000_000_000);
        let id = sign_hit(&key, &back[1], later).unwrap();
        assert_eq!(open_hit(&key, &id, later).unwrap().title, "Karma Police (Live)");
        let says = hit_says(&key, &id, later).unwrap();
        assert_eq!((says.isrc, says.title), (live.isrc, Some(live.title)));
        assert!(kept_hits("not json").is_empty() && kept_hits("[{\"s\":\"nowhere\"}]").is_empty());
    }

    /// A song's row found for an album's list may be filed under another album: its year is that one's.
    #[test]
    fn a_year_is_told_only_with_its_own_album() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let row = hit(TrackKind::Song, "Karma Police", "Radiohead");
        let year = |album: &str| {
            let at = Listing { album: Some(album.into()), ..Listing::default() };
            hit_says(&key, &sign_listed(&key, &row, &at, UnixMs(5)).unwrap(), UnixMs(6)).unwrap().year
        };
        assert_eq!((year("OK Computer"), year("The Best Of")), (Some(1997), None));
        let upload = hit(TrackKind::Upload, "Karma Police", "SomeChannel");
        let says = hit_says(&key, &sign_hit(&key, &upload, UnixMs(5)).unwrap(), UnixMs(6)).unwrap();
        assert_eq!(says.title, None, "an uploader's text");
    }

    #[test]
    fn a_found_upload_is_the_song_that_was_looked_for() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let row = hit(TrackKind::Video, "Touch Off - UVERworld [Opening]", "SomeChannel");
        let wanted = Wished { title: "Touch off", artist: "UVERworld" };
        let id = sign_found(&key, &row, wanted, UnixMs(5)).unwrap();
        let s = open_hit(&key, &id, UnixMs(6)).unwrap();
        assert_eq!((s.title.as_str(), s.artists[0].name.as_str()), ("Touch Off [Opening]", "UVERworld"));
    }

    #[test]
    fn an_uploads_title_names_the_artist_not_its_channel() {
        let own = |v: &str| v.to_owned();
        let of = |k, t: &str| names(k, own(t), vec![own("SomeChannel")], None);
        assert_eq!(of(TrackKind::Video, "Radiohead - Karma Police"), (own("Karma Police"), vec![own("Radiohead")]));
        assert_eq!(of(TrackKind::Video, "Karma Police"), (own("Karma Police"), vec![own("SomeChannel")]));
        assert_eq!(of(TrackKind::Song, "Suite - Part 1"), (own("Suite - Part 1"), vec![own("SomeChannel")]));
        assert_eq!(of(TrackKind::Upload, "02 Karma  Police"), (own("Karma Police"), vec![own("SomeChannel")]));
        assert_eq!(
            of(TrackKind::Song, "02 Karma Police"),
            (own("02 Karma Police"), vec![own("SomeChannel")]),
            "the label's"
        );
    }
}
