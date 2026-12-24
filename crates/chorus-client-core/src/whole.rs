//! Albums and artists in full, as pages of rows [G-366]: every track of an album and every album of
//! an artist, whatever part of them is here. The server gives the lists (online only); a row says
//! what opening or playing it needs.

use chorus_wire::library::TrackDto;
use chorus_wire::playlists::EntryLookup;
use chorus_wire::whole::{
    AlbumCardDto, AlbumSavingDto, FullAlbumDto, FullArtistDto, FullTrackDto, PlayWithDto, SongFound,
};

use crate::api::{Api, Failure};
use crate::format::clock;

/// A page to open. `0` is the server's `at`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Album(String),
    Artist(String),
}

/// What a row does.
#[derive(Debug, Clone, PartialEq)]
pub enum Does {
    Open(Place),
    Play(PlayWithDto),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FullRow {
    pub title: String,
    /// The rest of the line, dim.
    pub more: String,
    /// Whether it is here: a song to play as it is, an album with a song here as a file.
    pub here: bool,
    pub does: Does,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FullPage {
    /// `None` for a choice among offers: it has no address.
    pub place: Option<Place>,
    pub title: String,
    /// One line under the title.
    pub sub: String,
    pub rows: Vec<FullRow>,
}

/// A song nobody had a stream for, after the providers were asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    /// This is it: the offer's `hit`.
    Sure(String),
    /// A person chooses from this page.
    Choose(FullPage),
    /// Why there is nothing to play.
    Nothing(String),
}

/// Why a song that was looked for can't be had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Absent {
    /// Those asked don't have it, or it has no name to ask for.
    Nowhere(&'static str),
    /// Not everybody answered: who didn't, and why.
    Unanswered(String),
}

impl Absent {
    fn of(found: &SongFound) -> Self {
        match found.outcome {
            EntryLookup::NoProvider => {
                let why = found.why.clone();
                Self::Unanswered(why.unwrap_or_else(|| "no stream source answered: try again later".to_owned()))
            }
            EntryLookup::NoName => Self::Nowhere("this song has no artist to look for"),
            EntryLookup::Found | EntryLookup::Unsure | EntryLookup::NoResult => {
                Self::Nowhere("no stream source has this song")
            }
        }
    }

    pub fn said(self) -> String {
        match self {
            Self::Nowhere(why) => why.to_owned(),
            Self::Unanswered(why) => why,
        }
    }
}

pub async fn open(api: &Api, place: Place) -> Result<FullPage, Failure> {
    Ok(match &place {
        Place::Album(at) => album_page(api.full_album(at).await?),
        Place::Artist(at) => artist_page(api.full_artist(at).await?),
    })
}

/// Look for a song that plays with `find`. `title` names it on the page of choices.
pub async fn find(api: &Api, id: &str, title: &str) -> Result<Found, Failure> {
    Ok(found(api.find_song(id).await?, title))
}

/// The parts that say something, joined with " · ".
/// The song a listed one plays: itself, the one the providers surely have, or (`false`) their best
/// guess; [`Absent`] when they have nothing. A stream gets its place here.
pub async fn best(api: &Api, play: &PlayWithDto) -> Result<Result<(TrackDto, bool), Absent>, Failure> {
    let (hit, sure) = match play {
        PlayWithDto::Ours { track } => return Ok(Ok(((**track).clone(), true))),
        PlayWithDto::Hit { id } => (id.clone(), true),
        PlayWithDto::Find { id } => {
            let found = api.find_song(id).await?;
            let sure = found.outcome == EntryLookup::Found;
            let absent = Absent::of(&found);
            match found.offers.into_iter().find_map(|o| o.hit) {
                Some(hit) => (hit, sure),
                None => return Ok(Err(absent)),
            }
        }
    };
    Ok(Ok((api.materialise(&hit).await?.track, sure)))
}

fn line(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

pub fn album_page(a: FullAlbumDto) -> FullPage {
    let artists: Vec<&str> = a.artists.iter().map(|c| c.name.as_str()).collect();
    let credit = artists.join(", ");
    let sub = line([
        Some(credit.clone()),
        a.date.clone(),
        a.album_type.clone(),
        a.label.clone(),
        (!a.complete).then(|| "only the songs we know of".to_owned()),
        a.saving.map(|s| match s {
            AlbumSavingDto::Looking => "looking for its songs".to_owned(),
            AlbumSavingDto::Nothing => "no song of it was surely found: choose them one by one".to_owned(),
        }),
    ]);
    let people = a.artists.iter().filter_map(|c| {
        let place = Place::Artist(c.at.clone()?);
        Some(FullRow { title: c.name.clone(), more: "all albums".into(), here: false, does: Does::Open(place) })
    });
    let rows = people.chain(a.tracks.into_iter().map(|t| track_row(t, &credit))).collect();
    FullPage { place: Some(Place::Album(a.at)), title: a.title, sub, rows }
}

fn track_row(t: FullTrackDto, credit: &str) -> FullRow {
    let artists = t.artists.join(", ");
    let number = t.number.map_or_else(String::new, |n| format!("{n:>2}  "));
    let stream = match &t.play {
        PlayWithDto::Ours { .. } => None,
        PlayWithDto::Hit { .. } => Some("stream".to_owned()),
        PlayWithDto::Find { .. } => Some("looked for when played".to_owned()),
    };
    FullRow {
        title: format!("{number}{}", t.title),
        more: line([(artists != credit).then_some(artists), t.duration_ms.map(clock), stream]),
        here: matches!(t.play, PlayWithDto::Ours { .. }),
        does: Does::Play(t.play),
    }
}

pub fn artist_page(a: FullArtistDto) -> FullPage {
    let held = a.albums.iter().filter(|c| c.held > 0).count();
    let sub = line([
        Some(format!("{} albums, {held} with songs here", a.albums.len())),
        (!a.complete).then(|| a.why.unwrap_or_else(|| "only the albums we know of".to_owned())),
    ]);
    let rows = a.albums.into_iter().map(card_row).collect();
    FullPage { place: Some(Place::Artist(a.at)), title: a.name, sub, rows }
}

fn card_row(c: AlbumCardDto) -> FullRow {
    let songs = match (c.held, c.tracks) {
        (0, Some(n)) => Some(format!("{n} songs")),
        (0, None) => None,
        (held, Some(n)) => Some(format!("{held} of {n} songs here")),
        (held, None) => Some(format!("{held} songs here")),
    };
    // Our own edition recognises our files best.
    let at = c.ours.map_or(c.at, |id| format!("chorus:{id}"));
    FullRow {
        title: c.title,
        more: line([c.date, c.album_type, songs]),
        here: c.held > 0,
        does: Does::Open(Place::Album(at)),
    }
}

pub fn found(f: SongFound, title: &str) -> Found {
    let absent = Absent::of(&f);
    let offers = f.offers.into_iter().filter_map(|h| {
        let badge = h.badge().to_owned();
        Some(FullRow {
            more: line([Some(h.artists.join(", ")), h.album, h.duration_ms.map(clock), Some(badge)]),
            title: h.title,
            here: false,
            does: Does::Play(PlayWithDto::Hit { id: h.hit? }),
        })
    });
    let rows: Vec<FullRow> = offers.collect();
    match (f.outcome, rows.first().map(|r| &r.does)) {
        (EntryLookup::Found, Some(Does::Play(PlayWithDto::Hit { id }))) => Found::Sure(id.clone()),
        (EntryLookup::Found | EntryLookup::Unsure, Some(_)) => Found::Choose(FullPage {
            place: None,
            title: format!("Which one is {title}?"),
            sub: "none of these is surely it".into(),
            rows,
        }),
        _ => Found::Nothing(absent.said()),
    }
}

/// Save the album, and say in one line what came of it.
pub async fn save(api: &Api, at: &str) -> Result<String, Failure> {
    let s = api.save_album(at).await?;
    let left = if s.left == 0 { String::new() } else { format!("; looking for {} more songs", s.left) };
    Ok(match s.album {
        Some(_) => format!("album loved, {} streams added{left}", s.songs),
        None => format!("looking for its {} songs: the album is loved when one is found", s.left),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_album_says_what_is_missing_and_how_each_song_plays() {
        let album = json!({
            "at": "musicbrainz:x", "title": "Untrue", "album_type": "album", "date": "2007", "label": null,
            "cover_url": null, "list_from": "musicbrainz", "complete": false,
            "artists": [{"name": "Burial", "at": "musicbrainz:y"}],
            "tracks": [{"disc": 1, "number": 2, "title": "Archangel", "artists": ["Burial"], "duration_ms": 238_000,
                        "play": {"kind": "find", "id": "f"}}],
        });
        let page = album_page(serde_json::from_value(album).unwrap());
        assert_eq!(page.sub, "Burial · 2007 · album · only the songs we know of");
        assert_eq!(page.rows[0].does, Does::Open(Place::Artist("musicbrainz:y".into())));
        let song = &page.rows[1];
        assert_eq!((song.title.as_str(), song.more.as_str()), (" 2  Archangel", "3:58 · looked for when played"));
        assert!(!song.here);
    }

    #[test]
    fn an_album_we_have_opens_as_ours() {
        let uid = "0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c11";
        let artist = json!({"at": "catalogue:a", "name": "Burial", "list_from": "catalogue", "complete": true, "albums": [
            {"at": "catalogue:b", "title": "Untrue", "date": "2007", "album_type": "album", "tracks": 13,
             "ours": uid, "held": 2, "cover_url": null}]});
        let page = artist_page(serde_json::from_value(artist).unwrap());
        assert_eq!(page.rows[0].does, Does::Open(Place::Album(format!("chorus:{uid}"))));
        assert_eq!(page.rows[0].more, "2007 · album · 2 of 13 songs here");
    }

    #[test]
    fn nothing_is_chosen_for_the_person() {
        let none = |outcome, why: Option<&str>| SongFound { outcome, offers: Vec::new(), why: why.map(str::to_owned) };
        let nothing = |f| if let Found::Nothing(why) = found(f, "x") { why } else { panic!("there is nothing") };
        assert_eq!(nothing(none(EntryLookup::NoResult, None)), "no stream source has this song");
        assert_eq!(nothing(none(EntryLookup::NoProvider, None)), "no stream source answered: try again later");
        assert_eq!(nothing(none(EntryLookup::NoProvider, Some("YouTube is down"))), "YouTube is down");
        let offer = json!({"hit": "h", "provider": "ytmusic", "kind": "song", "provider_ref": "4IJI6soiQhI",
            "title": "Raver", "artists": ["Burial"], "album": null, "duration_ms": null, "year": null, "cover_url": null,
            "explicit": false, "version": "original", "album_type": null, "web_url": null});
        let found_as = |outcome| {
            let offers = vec![serde_json::from_value(offer.clone()).unwrap()];
            found(SongFound { outcome, offers, why: None }, "Raver")
        };
        assert_eq!(found_as(EntryLookup::Found), Found::Sure("h".into()));
        let Found::Choose(page) = found_as(EntryLookup::Unsure) else { panic!("it must ask") };
        assert_eq!(page.title, "Which one is Raver?");
    }
}
