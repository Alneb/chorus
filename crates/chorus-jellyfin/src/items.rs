//! Lists and single items: `/Items` with its filters and sorts, `/Artists`, `/Genres`, what is new,
//! similar ones, and instant mixes.

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::response::{IntoResponse, Response};
use chorus_domain::entity::Genre;
use chorus_domain::id::{Id, PlaylistId};
use chorus_domain::key::{KeyKind, sort_key};
use chorus_domain::scope::Scope;
use chorus_services::discover::beyond::{Rooms, Typed};
use chorus_services::discover::guid::is_streams;
use chorus_services::listing::{FirstPage, ListKind, ListSort, ListWish, Marks, NameRange};
use chorus_services::model::{DeviceRow, GenreRow, ListScope, Named, PlaylistRow, TrackRow, Years};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::dto::{self, Look};
use crate::found::More;
use crate::request::{Call, Refused, guid, named};
use crate::{JellyfinState, found, playlists};

/// What a search looks through at most, best first.
const FOUND: u32 = 500;
/// Songs in an instant mix, unless the app says otherwise.
const MIX: usize = 200;

/// One place in a list: the row to read when its page is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    Song(i64),
    Album(i64),
    Artist(i64),
    /// Its length is read with its songs, so only for the page shown.
    Playlist(PlaylistId),
    /// Already described (genres are read whole: there are few).
    Ready(Value),
}

pub(crate) async fn answer(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    let body = match *path {
        ["items"] => list(app, call, device).await?,
        ["items", "latest"] => latest(app, call, device).await?,
        ["items", "filters" | "filters2"] => filters(app).await?,
        ["items", "root"] => dto::library(&app.server_id),
        ["artists"] => of_kind(app, call, device, ListKind::Artists { leads: false }).await?,
        ["artists", "albumartists"] => of_kind(app, call, device, ListKind::Artists { leads: true }).await?,
        // Nothing here says who released what; an app's filters wait for an answer.
        ["studios"] => dto::page(Vec::new(), 0, 0),
        ["genres" | "musicgenres"] => {
            let all = genres(app, call).await?;
            paged(app, call, device, all).await?
        }
        ["items", id] if Uuid::parse_str(id).is_ok_and(|id| id == dto::LIBRARY) => dto::library(&app.server_id),
        ["items", id] => by_id(app, call, device, id).await?.ok_or(Refused::NotFound("item"))?,
        // A mix is asked for to play it, and begins with the song.
        [_, id, "instantmix"] => mix(app, call, device, found::used(app, device, id).await?).await?,
        [_, id, "similar"] => similar(app, call, device, id).await?,
        _ => return Err(Refused::NotFound("this part of Jellyfin's API is not here")),
    };
    Ok(Json(body).into_response())
}

/// The kinds an app asks for that exist here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Rows(ListKind),
    Playlists,
    Genres,
}

fn asked(call: &Call) -> Option<Vec<Asked>> {
    let types = call.list("includeitemtypes");
    let of = |t: &&str| match t.to_ascii_lowercase().as_str() {
        "audio" => Some(Asked::Rows(ListKind::Songs)),
        "musicalbum" => Some(Asked::Rows(ListKind::Albums)),
        "musicartist" => Some(Asked::Rows(ListKind::Artists { leads: true })),
        "playlist" => Some(Asked::Playlists),
        "musicgenre" | "genre" => Some(Asked::Genres),
        // Films and the rest: there are none.
        _ => None,
    };
    (!types.is_empty()).then(|| types.iter().filter_map(of).collect())
}

/// The item an id names. A song a search showed is read as it was shown, and gets no row by it.
async fn by_id(app: &JellyfinState, call: &Call, device: &DeviceRow, raw: &str) -> Result<Option<Value>, Refused> {
    match (found::find(app, raw).await?, Uuid::parse_str(raw)) {
        (Some(item), Ok(_)) => Ok(Some(found::as_asked(one(app, call, device, item).await?, raw))),
        (None, Ok(id)) => found::item(app, id, true).await,
        (_, Err(_)) => Ok(None),
    }
}

/// The items `ids=` names, in that order.
async fn by_ids(app: &JellyfinState, call: &Call, device: &DeviceRow) -> Result<Vec<Place>, Refused> {
    let ids = call.ids("ids")?;
    let mut found = found::find_all(app, &ids).await?;
    let mut places = Vec::new();
    for id in ids {
        match found.remove(&id) {
            Some(song) if is_streams(id) => {
                places.push(Place::Ready(found::as_asked(one(app, call, device, song).await?, &guid(id))));
            }
            Some(Named::Track(t)) => places.push(Place::Song(t.raw())),
            Some(Named::Album(a)) => places.push(Place::Album(a.raw())),
            Some(Named::Artist(a)) => places.push(Place::Artist(a.raw())),
            Some(other) => places.push(Place::Ready(one(app, call, device, other).await?)),
            None if id == dto::LIBRARY => places.push(Place::Ready(dto::library(&app.server_id))),
            None => places.extend(found::item(app, id, call.wants("mediasources")).await?.map(Place::Ready)),
        }
    }
    Ok(places)
}

/// `/Items`.
async fn list(app: &JellyfinState, call: &Call, device: &DeviceRow) -> Result<Value, Refused> {
    if call.get("ids").is_some() {
        let places = by_ids(app, call, device).await?;
        return paged(app, call, device, places).await;
    }
    if let Some(items) = in_a_found_page(app, call, device).await? {
        return paged(app, call, device, items).await;
    }
    let mut scope = ListScope::default();
    let mut usual = ListKind::Albums;
    if let Some(parent) = call.get("parentid")
        && Uuid::parse_str(parent).is_ok_and(|p| p != dto::LIBRARY)
    {
        match named(app, parent).await? {
            Named::Playlist(p) => return playlists::songs(app, call, device, p).await,
            Named::Album(a) => (scope.albums, usual) = (Some(vec![a.raw()]), ListKind::Songs),
            Named::Artist(a) => scope.album_artists = Some(vec![a.raw()]),
            Named::Genre(g) => scope.genres = Some(vec![g.raw()]),
            Named::Track(_) => return Ok(dto::page(Vec::new(), 0, 0)),
        }
    }
    let kinds = asked(call).unwrap_or_else(|| vec![Asked::Rows(usual)]);
    if let [Asked::Rows(kind)] = *kinds {
        return only(app, call, device, kind, scope).await;
    }
    let mut places = Vec::new();
    let mut open = Vec::new();
    for kind in kinds {
        match kind {
            Asked::Rows(kind) => {
                let wish = wish(app, call, kind, scope.clone()).await?;
                open.extend(is_open(&wish).then_some(kind));
                places.extend(rows(app, call, device, kind, wish).await?);
            }
            Asked::Playlists => places.extend(own_playlists(app, call, device).await?),
            Asked::Genres => places.extend(genres(app, call).await?),
        }
    }
    beyond(app, call, device, &open, &mut places).await?;
    paged(app, call, device, places).await
}

/// What is in the album or artist of a streaming provider that a list is asked for; `None`: it is of the library.
async fn in_a_found_page(app: &JellyfinState, call: &Call, device: &DeviceRow) -> Result<Option<Vec<Place>>, Refused> {
    for name in ["parentid", "albumids", "albumartistids", "artistids", "contributingartistids"] {
        if call.get(name).is_none() {
            continue;
        }
        let ids = call.ids(name)?;
        let [id] = ids.as_slice() else { continue };
        let songs = asked(call).is_some_and(|kinds| kinds.contains(&Asked::Rows(ListKind::Songs)));
        let of = if songs { found::Of::Songs } else { found::Of::Albums };
        if let Some(items) = found::inside(app, device, *id, of, call.wants("mediasources")).await? {
            return Ok(Some(items.into_iter().map(Place::Ready).collect()));
        }
    }
    Ok(None)
}

async fn of_kind(app: &JellyfinState, call: &Call, device: &DeviceRow, kind: ListKind) -> Result<Value, Refused> {
    only(app, call, device, kind, ListScope::default()).await
}

/// A page of the rows of one kind. A shuffled list is dealt from the device's own deck: Finamp asks for
/// every page of one from its start.
async fn only(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    kind: ListKind,
    scope: ListScope,
) -> Result<Value, Refused> {
    let wish = wish(app, call, kind, scope).await?;
    let page = call.page();
    let shuffled = wish.sorts.iter().any(|(s, _)| *s == ListSort::Random);
    if !shuffled || call.get("searchterm").is_some() || page.1 == 0 || call.get("limit").is_none() {
        let open: Vec<ListKind> = is_open(&wish).then_some(kind).into_iter().collect();
        let mut places = rows(app, call, device, kind, wish).await?;
        beyond(app, call, device, &open, &mut places).await?;
        return paged(app, call, device, places).await;
    }
    let who = (device.user.id, device.id);
    let dealt = app.lists.deal(app.svc(), who, kind, wish, page, FirstPage::GoesOn).await?;
    let places = dealt.ids.iter().map(|id| place(kind, *id)).collect();
    Ok(dto::page(described(app, call, device, places).await?, dealt.total, page.0))
}

/// Whether what the streaming providers have may follow a list: it is narrowed by nothing that isn't known of
/// theirs (a love, a genre, an album here).
fn is_open(wish: &ListWish) -> bool {
    wish.loved != Some(true)
        && wish.played != Some(true)
        && wish.names == NameRange::default()
        && wish.years.is_empty()
        && wish.scope == ListScope { streams: true, ..ListScope::default() }
}

/// What the providers have of the `open` kinds for the words of a search, after all the library has for them. It
/// follows the first page only: an app that pages on reads the library to its end.
async fn beyond(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    open: &[ListKind],
    places: &mut Vec<Place>,
) -> Result<(), Refused> {
    let (start, limit) = call.page();
    let room = limit.saturating_sub(places.len());
    let Some(words) = call.get("searchterm").filter(|_| start == 0 && room > 0 && device.allows(Scope::Stream)) else {
        return Ok(());
    };
    let mut rooms = Rooms::default();
    for kind in open {
        match kind {
            ListKind::Songs => rooms.songs = room,
            ListKind::Albums => rooms.albums = room,
            ListKind::Artists { .. } => rooms.artists = room,
        }
    }
    let heard = app.discover.typed(Typed { device: device.id, words, rooms }).await;
    let library = app.svc().library();
    for kind in open {
        let mine: Vec<i64> = places.iter().filter_map(|p| p.row_of(*kind)).collect();
        let more = match kind {
            ListKind::Songs => {
                found::songs(app, &heard, &library.track_rows(&mine).await?, call.wants("mediasources")).await
            }
            ListKind::Albums => found::albums(app, &heard, &library.album_rows(&mine).await?).await,
            ListKind::Artists { .. } => found::artists(app, &heard, &library.artist_rows(&mine).await?).await,
        };
        places.extend(more.into_iter().map(|m| match m {
            More::Here(id) => place(*kind, id),
            More::Found(item) => Place::Ready(item),
        }));
    }
    places.truncate(limit);
    Ok(())
}

impl Place {
    /// Its row, if it is of this kind.
    const fn row_of(&self, kind: ListKind) -> Option<i64> {
        match (self, kind) {
            (Self::Song(id), ListKind::Songs)
            | (Self::Album(id), ListKind::Albums)
            | (Self::Artist(id), ListKind::Artists { .. }) => Some(*id),
            _ => None,
        }
    }
}

const fn place(kind: ListKind, id: i64) -> Place {
    match kind {
        ListKind::Songs => Place::Song(id),
        ListKind::Albums => Place::Album(id),
        ListKind::Artists { .. } => Place::Artist(id),
    }
}

/// The rows of `kind` that `wish` and the request's search ask for, in its order.
async fn rows(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    kind: ListKind,
    wish: ListWish,
) -> Result<Vec<Place>, Refused> {
    let place = |id: &i64| place(kind, *id);
    let within = app.lists.ids(app.svc(), device.user.id, kind, wish).await?;
    let Some(words) = call.get("searchterm") else { return Ok(within.iter().map(place).collect()) };
    let within: HashSet<i64> = within.iter().copied().collect();
    let s = &app.search;
    let internal = |e: &dyn std::fmt::Display| Refused::internal(e);
    let found: Vec<i64> = match kind {
        ListKind::Songs => {
            s.tracks(words, FOUND, 0).await.map_err(|e| internal(&e))?.iter().map(|r| r.id.raw()).collect()
        }
        ListKind::Albums => {
            s.albums(words, FOUND, 0).await.map_err(|e| internal(&e))?.iter().map(|r| r.id.raw()).collect()
        }
        ListKind::Artists { .. } => {
            s.artists(words, FOUND, 0).await.map_err(|e| internal(&e))?.iter().map(|r| r.id.raw()).collect()
        }
    };
    // The best match first, whatever order was asked for.
    Ok(found.iter().filter(|id| within.contains(id)).map(place).collect())
}

/// Row ids of the parameter `name`, those that are of the kind `pick` wants. `None`: not asked.
async fn ids_of(
    app: &JellyfinState,
    call: &Call,
    names: &[&str],
    pick: fn(Named) -> Option<i64>,
) -> Result<Option<Vec<i64>>, Refused> {
    let mut asked = Vec::new();
    for name in names {
        asked.extend(call.ids(name)?);
    }
    if asked.is_empty() {
        return Ok(None);
    }
    Ok(Some(found::find_all(app, &asked).await?.into_values().filter_map(pick).collect()))
}

/// The request's filters and sorts.
async fn wish(app: &JellyfinState, call: &Call, kind: ListKind, mut scope: ListScope) -> Result<ListWish, Refused> {
    let artist = |n| if let Named::Artist(a) = n { Some(a.raw()) } else { None };
    if let Some(ids) =
        ids_of(app, call, &["albumids"], |n| if let Named::Album(a) = n { Some(a.raw()) } else { None }).await?
    {
        scope.albums = Some(ids);
    }
    if let Some(ids) = ids_of(app, call, &["artistids", "contributingartistids"], artist).await? {
        scope.artists = Some(ids);
    }
    if let Some(ids) = ids_of(app, call, &["albumartistids"], artist).await? {
        scope.album_artists = Some(ids);
    }
    if let Some(ids) =
        ids_of(app, call, &["genreids"], |n| if let Named::Genre(g) = n { Some(g.raw()) } else { None }).await?
    {
        scope.genres = Some(ids);
    }
    let named = call.names("genres");
    if !named.is_empty() {
        let mut ids = Vec::new();
        for name in named {
            ids.extend(app.svc().genres().genre_named(name).await?.map(Id::<Genre>::raw));
        }
        scope.genres = Some(ids);
    }
    let raw = |n: Named| {
        Some(match n {
            Named::Track(t) => t.raw(),
            Named::Album(a) => a.raw(),
            Named::Artist(a) => a.raw(),
            Named::Playlist(_) | Named::Genre(_) => return None,
        })
    };
    let filters = call.list("filters");
    let says = |f: &str| filters.iter().any(|x| x.eq_ignore_ascii_case(f)).then_some(true);
    let unplayed = says("isunplayed").map(|_| false);
    let loved = call.flag("isfavorite").or_else(|| says("isfavorite")).or_else(|| says("isfavoriteorlikes"));
    let played = call.flag("isplayed").or_else(|| says("isplayed")).or(unplayed);
    // The library's lists are what is here. What somebody searches for, loves or played may be a stream,
    // and an artist's or album's page is all of it that plays.
    scope.streams = call.get("searchterm").is_some()
        || loved == Some(true)
        || played == Some(true)
        || [&scope.albums, &scope.artists, &scope.album_artists].iter().any(|side| side.is_some());
    Ok(ListWish {
        sorts: sorts(call, kind),
        loved,
        played,
        names: names(call),
        years: call.list("years").iter().filter_map(|y| y.parse().ok()).collect(),
        without: ids_of(app, call, &["excludeitemids"], raw).await?.unwrap_or_default(),
        scope,
    })
}

fn names(call: &Call) -> NameRange {
    let of = |name| call.get(name).map(str::to_owned);
    NameRange { starts_with: of("namestartswith"), from: of("namestartswithorgreater"), below: of("namelessthan") }
}

/// Jellyfin's names for sorts, in lower case.
const SORTS: [(&str, ListSort); 18] = [
    ("sortname", ListSort::Name),
    ("name", ListSort::Name),
    ("album", ListSort::Album),
    ("albumartist", ListSort::Artist),
    ("artist", ListSort::Artist),
    ("parentindexnumber", ListSort::Disc),
    ("indexnumber", ListSort::Number),
    ("datecreated", ListSort::Added),
    ("datelastcontentadded", ListSort::Added),
    ("premieredate", ListSort::Year),
    ("productionyear", ListSort::Year),
    ("runtime", ListSort::Length),
    ("playcount", ListSort::Plays),
    ("dateplayed", ListSort::LastPlayed),
    ("communityrating", ListSort::Rating),
    ("criticrating", ListSort::Rating),
    ("officialrating", ListSort::Rating),
    ("random", ListSort::Random),
];

/// `SortBy` and `SortOrder`, each a list; the last direction holds for the sorts after it.
fn sorts(call: &Call, kind: ListKind) -> Vec<(ListSort, bool)> {
    let turned: Vec<bool> = call.list("sortorder").iter().map(|o| o.to_ascii_lowercase().starts_with("desc")).collect();
    let mut out = Vec::new();
    for (i, by) in call.list("sortby").iter().enumerate() {
        // One it doesn't know is left out, as Jellyfin does.
        let Some((_, sort)) = SORTS.iter().find(|(name, _)| by.eq_ignore_ascii_case(name)) else { continue };
        out.push((*sort, turned.get(i).or(turned.last()).copied().unwrap_or(false)));
    }
    let songs = kind == ListKind::Songs;
    if out.is_empty() && songs {
        out.push((ListSort::Album, false));
    }
    if songs && matches!(out.last(), Some((ListSort::Album | ListSort::Year | ListSort::Artist, _))) {
        // Songs that share all that stay in their album's order.
        out.extend([(ListSort::Album, false), (ListSort::Disc, false), (ListSort::Number, false)]);
    }
    if !out.iter().any(|(s, _)| *s == ListSort::Name) {
        out.push((ListSort::Name, false));
    }
    out
}

/// Whether a playlist or genre is within the names and words asked for.
fn matches(call: &Call, name: &str) -> bool {
    let key = sort_key(name, KeyKind::Text);
    let is = |param: &str, test: fn(&str, &str) -> bool| {
        call.get(param).is_none_or(|v| test(&key, &sort_key(v, KeyKind::Text)))
    };
    is("searchterm", |k, v| k.contains(v))
        && is("namestartswith", |k, v| k.starts_with(v))
        && is("namestartswithorgreater", |k, v| k >= v)
        && is("namelessthan", |k, v| k < v)
}

fn turned(call: &Call) -> bool {
    call.list("sortorder").first().is_some_and(|o| o.to_ascii_lowercase().starts_with("desc"))
}

/// Whether the caller only wants hearts, which playlists and genres don't have.
fn only_loved(call: &Call) -> bool {
    call.flag("isfavorite") == Some(true) || call.list("filters").iter().any(|f| f.eq_ignore_ascii_case("isfavorite"))
}

async fn own_playlists(app: &JellyfinState, call: &Call, device: &DeviceRow) -> Result<Vec<Place>, Refused> {
    if only_loved(call) {
        return Ok(Vec::new());
    }
    let mut all: Vec<PlaylistRow> = app.svc().playlists().playlists(device.user.id).await?;
    all.retain(|p| matches(call, &p.name));
    if call.list("sortby").first().is_some_and(|s| s.eq_ignore_ascii_case("datecreated")) {
        all.sort_by_key(|p| p.created_at.0);
    } else {
        all.sort_by_cached_key(|p| sort_key(&p.name, KeyKind::Text));
    }
    if turned(call) {
        all.reverse();
    }
    Ok(all.iter().map(|p| Place::Playlist(p.id)).collect())
}

/// What a list of songs or albums can be narrowed to.
async fn filters(app: &JellyfinState) -> Result<Value, Refused> {
    let genres = app.svc().genres().genres().await?;
    let names: Vec<_> = genres.iter().map(|g| &g.name).collect();
    let years: Vec<_> = app.svc().library().album_years().await?.iter().map(|y| y.year).collect();
    Ok(json!({ "Genres": names, "Years": years, "Tags": [], "OfficialRatings": [] }))
}

async fn genres(app: &JellyfinState, call: &Call) -> Result<Vec<Place>, Refused> {
    if only_loved(call) {
        return Ok(Vec::new());
    }
    let mut all: Vec<GenreRow> = app.svc().genres().genres().await?;
    all.retain(|g| matches(call, &g.name));
    if turned(call) {
        all.reverse();
    }
    Ok(all.iter().map(|g| Place::Ready(dto::genre(&app.server_id, g))).collect())
}

/// The request's page of `places`, described.
async fn paged(app: &JellyfinState, call: &Call, device: &DeviceRow, places: Vec<Place>) -> Result<Value, Refused> {
    let (start, limit) = call.page();
    let total = places.len();
    let shown: Vec<Place> = places.into_iter().skip(start).take(limit).collect();
    Ok(dto::page(described(app, call, device, shown).await?, total, start))
}

/// Every place as an item, in order; one whose row is gone is left out.
async fn described(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    places: Vec<Place>,
) -> Result<Vec<Value>, Refused> {
    let (mut songs, mut albums, mut artists) = (Vec::new(), Vec::new(), Vec::new());
    let mut lists = HashMap::new();
    for p in &places {
        match p {
            Place::Song(id) => songs.push(*id),
            Place::Album(id) => albums.push(*id),
            Place::Artist(id) => artists.push(*id),
            Place::Playlist(id) => {
                lists.insert(*id, playlists::one(app, device, *id).await?);
            }
            Place::Ready(_) => {}
        }
    }
    let library = app.svc().library();
    let album_rows = library.album_rows(&albums).await?;
    let artist_rows = dto::by_id(library.artist_rows(&artists).await?, |a| a.id);
    let song_rows = library.track_rows(&songs).await?;
    let looks = Looks::of(app, device, &song_rows).await?;
    let look = looks.look(app, call.wants("mediasources"));
    let (song_rows, album_rows) = (dto::by_id(song_rows, |t| t.id), dto::by_id(album_rows, |a| a.id));
    Ok(places
        .into_iter()
        .filter_map(|p| match p {
            Place::Song(id) => song_rows.get(&id).map(|t| look.song(t)),
            Place::Album(id) => album_rows.get(&id).map(|a| look.album(a)),
            Place::Artist(id) => artist_rows.get(&id).map(|a| look.artist(a)),
            Place::Playlist(id) => lists.remove(&id),
            Place::Ready(v) => Some(v),
        })
        .collect())
}

/// What items are described with, read once for a page.
pub(crate) struct Looks {
    marks: std::sync::Arc<Marks>,
    genres: HashMap<String, chorus_domain::id::Uid<chorus_domain::entity::Genre>>,
    albums: HashMap<i64, chorus_services::model::AlbumRow>,
}

impl Looks {
    pub(crate) async fn of(app: &JellyfinState, device: &DeviceRow, songs: &[TrackRow]) -> Result<Self, Refused> {
        let mut on: Vec<i64> = songs.iter().map(|t| t.album_id.raw()).collect();
        on.sort_unstable();
        on.dedup();
        let svc = app.svc();
        Ok(Self {
            marks: app.lists.marks(svc, device.user.id).await?,
            genres: svc.genres().genre_ids().await?.into_iter().map(|(id, name)| (name, id)).collect(),
            albums: dto::by_id(svc.library().album_rows(&on).await?, |a| a.id),
        })
    }

    pub(crate) fn look<'a>(&'a self, app: &'a JellyfinState, sources: bool) -> Look<'a> {
        let Self { marks, genres, albums } = self;
        Look { server: &app.server_id, marks, genres, albums, sources }
    }
}

/// One item, described in full.
pub(crate) async fn one(app: &JellyfinState, call: &Call, device: &DeviceRow, item: Named) -> Result<Value, Refused> {
    let place = match item {
        Named::Track(t) => {
            let row = app.svc().library().track(t).await?.ok_or(Refused::NotFound("song"))?;
            let looks = Looks::of(app, device, std::slice::from_ref(&row)).await?;
            return Ok(looks.look(app, true).song(&row));
        }
        Named::Album(a) => Place::Album(a.raw()),
        Named::Artist(a) => Place::Artist(a.raw()),
        Named::Playlist(p) => return playlists::one(app, device, p).await,
        Named::Genre(g) => {
            let all = app.svc().genres().genres().await?;
            let row = all.iter().find(|r| r.id == g).ok_or(Refused::NotFound("genre"))?;
            return Ok(dto::genre(&app.server_id, row));
        }
    };
    described(app, call, device, vec![place]).await?.pop().ok_or(Refused::NotFound("item"))
}

/// `/Items/Latest`: what came last, albums unless songs are asked for. A plain list, no page.
async fn latest(app: &JellyfinState, call: &Call, device: &DeviceRow) -> Result<Value, Refused> {
    let kind = match asked(call).as_deref() {
        Some([Asked::Rows(ListKind::Songs)]) => ListKind::Songs,
        Some([]) => return Ok(json!([])),
        _ => ListKind::Albums,
    };
    let wish = ListWish { sorts: vec![(ListSort::Added, true)], ..ListWish::default() };
    let ids = app.lists.ids(app.svc(), device.user.id, kind, wish).await?;
    let most = call.number("limit").map_or(20, |n| n as usize);
    let place = |id: &i64| if kind == ListKind::Songs { Place::Song(*id) } else { Place::Album(*id) };
    Ok(Value::Array(described(app, call, device, ids.iter().take(most).map(place).collect()).await?))
}

/// `…/{id}/InstantMix`: the user's mix around the item, a song itself first; for a playlist, over the
/// whole library.
async fn mix(app: &JellyfinState, call: &Call, device: &DeviceRow, item: Named) -> Result<Value, Refused> {
    let size = call.number("limit").map_or(MIX, |n| n as usize).min(FOUND as usize);
    let (svc, user) = (app.svc(), device.user.id);
    let tracks = if let Named::Playlist(_) = item {
        svc.library().mix(user, (Years::default(), None), size, None).await?.tracks
    } else {
        svc.recommend().mix_around(user, item, size, None).await?.tracks
    };
    let places: Vec<Place> = tracks.iter().map(|t| Place::Song(t.id.raw())).collect();
    let total = places.len();
    Ok(dto::page(described(app, call, device, places).await?, total, 0))
}

/// `…/{id}/Similar`: for an artist, the related ones that are here; else albums of the same genre.
async fn similar(app: &JellyfinState, call: &Call, device: &DeviceRow, raw: &str) -> Result<Value, Refused> {
    let Some(item) = found::find(app, raw).await? else {
        // Nothing is known around a song that was only shown.
        by_id(app, call, device, raw).await?.ok_or(Refused::NotFound("item"))?;
        return Ok(dto::page(Vec::new(), 0, 0));
    };
    let most = call.number("limit").map_or(12, |n| n as usize).min(100);
    let places: Vec<Place> = if let Named::Artist(a) = item {
        let related = app.svc().recommend().related_artists(device.user.id, a, most).await?;
        let here: Vec<Uuid> = related.iter().filter_map(|r| Some(r.artist.known.as_ref()?.uid.uuid())).collect();
        let rows = app.svc().ids().named(&here).await?;
        let row = |id| if let Some(Named::Artist(a)) = rows.get(id) { Some(Place::Artist(a.raw())) } else { None };
        here.iter().filter_map(row).collect()
    } else if let Some(genre) = app.svc().recommend().genre_of(item).await? {
        let without = if let Named::Album(a) = item { vec![a.raw()] } else { Vec::new() };
        let scope = ListScope { genres: Some(vec![genre.raw()]), ..ListScope::default() };
        let wish = ListWish { scope, without, sorts: vec![(ListSort::Random, false)], ..ListWish::default() };
        let ids = app.lists.ids(app.svc(), device.user.id, ListKind::Albums, wish).await?;
        ids.iter().take(most).map(|id| Place::Album(*id)).collect()
    } else {
        Vec::new()
    };
    let total = places.len();
    Ok(dto::page(described(app, call, device, places).await?, total, 0))
}
