//! Streamed songs whose provider names no album, put on the album their listens name [G-362]. Such a song is
//! filed as a single of its own; the scrobbler or the playlist it came from often said which album it is on.
//! Nothing is asked of anybody: only what is stored already is read.
//!
//! Album names in listens are often wrong, so a song moves only when all of this holds:
//!
//! * The listens are surely of this song: linked by a person, an id or a provider's sure answer, and their text
//!   has its artist, title and version. Plays from here say our own name for the album, which tells nothing.
//! * Most of those listens name one album, at least two of them, or one and a playlist's entry. Without
//!   listens, most of the playlist entries.
//! * It is no collection, concert or single, and not called like the song.
//! * An album of that artist and name that is here is used, if it lacks the song and the list kept of it does not
//!   say otherwise. A new one is made only for a name no other artist's songs are said to be on, and only when
//!   two witnesses speak for it: listens and playlist entries, counted over all the songs that would go there.
//! * Nobody edited the song or took it back from where this put it.
//!
//! Each move is one undoable event. A provider that names the song's album afterwards is believed
//! ([`WriteTx::was_put_by_listens`]).

use std::collections::{BTreeMap, HashMap, HashSet};

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::{Release, Track};
use chorus_domain::id::Id;
use chorus_domain::key::NameKey;
use chorus_domain::stream_match::text_key;
use chorus_domain::title::{RecordingVersion, Title, album_key, mentions_live, names_compilation};
use serde_json::json;
use sqlx::sqlite::SqliteConnection;

use crate::album_list::{ListedSong, SAME_SONG_MS, same_title, single};
use crate::library::{TagArtist, TagFacts, release_key};
use crate::merge::{Actor, Decision, Step};
use crate::{Result, Store, WriteTx};

/// Kinds of album a song isn't usually from.
const NOT_ITS_ALBUM: [&str; 4] = ["compilation", "live", "remix", "dj_mix"];

/// A streamed song that stands alone.
#[derive(sqlx::FromRow)]
struct Lone {
    track: i64,
    recording: i64,
    release: i64,
    title: String,
    ms: Option<i64>,
    artist: i64,
    who: String,
}

/// What a listen's text or a playlist's entry says a song is on, and how often.
#[derive(Debug, Clone, sqlx::FromRow)]
struct Said {
    recording: i64,
    title: String,
    artist: String,
    album: Option<String>,
    album_artist: Option<String>,
    /// 0 for a playlist's entry.
    listens: i64,
}

/// An album that is here.
#[derive(sqlx::FromRow)]
struct Album {
    release: i64,
    name: String,
    artist: i64,
    owned: bool,
    /// Hidden, a provider's single, or one of two albums of one name.
    unfit: bool,
    types: String,
    songs: i64,
}

impl Album {
    fn is_fit(&self) -> bool {
        !self.unfit && !NOT_ITS_ALBUM.iter().any(|t| self.types.contains(&format!("\"{t}\"")))
    }
}

/// The listens and playlist entries that must name an album before one is made.
const WITNESSES: i64 = 2;

/// Where a song goes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Onto {
    Here(i64),
    New { name: String, artist: String },
}

struct Move {
    song: Lone,
    onto: Onto,
}

/// A song's name as texts are compared with it.
struct Name {
    core: NameKey,
    version: RecordingVersion,
    artist: String,
}

impl Name {
    fn of(title: &str, artist: &str) -> Self {
        let title = Title::parse(title);
        Self { core: title.core_key(), version: title.version(), artist: text_key(artist) }
    }

    fn is_said_by(&self, s: &Said) -> bool {
        let title = Title::parse(&s.title);
        is_one_artist(&self.artist, &text_key(&s.artist))
            && title.core_key() == self.core
            && title.version() == self.version
    }
}

/// Whether two texts name one artist, one of them perhaps with guests.
fn is_one_artist(a: &str, b: &str) -> bool {
    let begins = |long: &str, short: &str| long.strip_prefix(short).is_some_and(|r| r.is_empty() || r.starts_with(' '));
    !a.is_empty() && !b.is_empty() && (begins(a, b) || begins(b, a))
}

/// Whether a name can be the album a song is from.
fn names_an_album(album: &str, song: &NameKey) -> bool {
    let key = text_key(album);
    !key.is_empty()
        && !key.ends_with(" single")
        && !mentions_live(album)
        && !names_compilation(album)
        && Title::parse(album).core_key() != *song
}

/// The album `said` surely puts the song on, as most of them spell it, and how many of them do.
fn album_said<'a>(song: &Name, said: &'a [Said]) -> Option<(&'a str, i64)> {
    let mut listens = 0;
    let mut entries = 0;
    let mut votes: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    let mut spelled: BTreeMap<&str, i64> = BTreeMap::new();
    for s in said.iter().filter(|s| song.is_said_by(s)) {
        let is_entry = s.listens == 0;
        listens += s.listens;
        entries += i64::from(is_entry);
        let theirs = s.album_artist.as_deref().is_none_or(|a| is_one_artist(&song.artist, &text_key(a)));
        let Some(album) = s.album.as_deref().filter(|_| theirs) else { continue };
        let vote = votes.entry(album_key(album)).or_default();
        vote.0 += s.listens;
        vote.1 += i64::from(is_entry);
        *spelled.entry(album).or_default() += s.listens.max(1);
    }
    let (key, (heard, listed)) = votes.into_iter().find(|(_, (heard, listed))| {
        if listens > 0 { heard * 2 > listens && heard + listed.min(&1) >= 2 } else { listed * 2 > entries }
    })?;
    let name = spelled.into_iter().filter(|(name, _)| album_key(name) == key).max_by_key(|(_, n)| *n)?.0;
    names_an_album(name, &song.core).then_some((name, heard + listed))
}

/// The songs that stand alone because nobody said what album they are on. `YouTube` and `SoundCloud` never say;
/// the other providers do, so a single there is one unless its key says that the name is ours.
async fn lone_songs(conn: &mut SqliteConnection) -> Result<Vec<Lone>> {
    Ok(sqlx::query_as(
        "SELECT t.id AS track, t.recording_id AS recording, r.id AS release, t.title,
                ifnull(t.duration_ms, rec.duration_ms) AS ms, p.artist_id AS artist, p.credited_as AS who
           FROM release r JOIN track t ON t.release_id = r.id JOIN recording rec ON rec.id = t.recording_id
           JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
           JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
          WHERE r.owned = 0 AND r.hidden = 0 AND r.mbid IS NULL AND lower(n.text) = lower(t.title)
            AND (SELECT COUNT(*) FROM track o WHERE o.release_id = r.id) = 1
            AND (SELECT COUNT(*) FROM track o WHERE o.recording_id = t.recording_id) = 1
            AND EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id)
            AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = t.recording_id AND c.kind <> 'remote')
            AND (r.tag_key LIKE '%' || char(31) || '%' || char(31) || 'single'
              OR NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = t.recording_id
                                AND ifnull(c.provider, '') NOT IN ('youtube', 'soundcloud')))
            AND NOT EXISTS (SELECT 1 FROM user_override o
                             WHERE (o.entity = 'track' AND o.id = t.id) OR (o.entity = 'recording' AND o.id = t.recording_id)
                                OR (o.entity = 'release' AND o.id = r.id)
                                OR (o.entity = 'release_group' AND o.id = r.release_group_id))
            AND t.id NOT IN (SELECT json_extract(e.payload, '$.track') FROM event e
                              WHERE e.undone_by IS NOT NULL AND e.kind = 'set_override'
                                AND json_extract(e.payload, '$.track') IS NOT NULL)
          ORDER BY t.id",
    )
    .fetch_all(conn)
    .await?)
}

/// What was said of the songs, by song.
async fn said(conn: &mut SqliteConnection) -> Result<HashMap<i64, Vec<Said>>> {
    let rows: Vec<Said> = sqlx::query_as(
        "SELECT k.recording_id AS recording, l.title, l.artist, l.release AS album, l.release_artist AS album_artist,
                COUNT(*) AS listens
           FROM listen_link k JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
          WHERE k.method IN ('manual', 'mbid', 'isrc', 'acoustid', 'provider') AND l.origin <> 'played'
          GROUP BY 1, 2, 3, 4, 5
          UNION ALL
         SELECT e.recording_id, json_extract(e.hints, '$.title'), json_extract(e.hints, '$.artist'),
                json_extract(e.hints, '$.album'), NULL, 0
           FROM playlist_entry e
          WHERE e.recording_id IS NOT NULL AND json_extract(e.hints, '$.album') IS NOT NULL
            AND json_extract(e.hints, '$.title') IS NOT NULL AND json_extract(e.hints, '$.artist') IS NOT NULL",
    )
    .fetch_all(conn)
    .await?;
    let mut by_song: HashMap<i64, Vec<Said>> = HashMap::new();
    for s in rows {
        by_song.entry(s.recording).or_default().push(s);
    }
    Ok(by_song)
}

/// The artists said to be on an album of each name: one of several is a collection, or two albums.
async fn artists_said(conn: &mut SqliteConnection) -> Result<HashMap<String, HashSet<String>>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT release, artist FROM listen WHERE release IS NOT NULL
          UNION
         SELECT json_extract(hints, '$.album'), json_extract(hints, '$.artist') FROM playlist_entry
          WHERE json_extract(hints, '$.album') IS NOT NULL AND json_extract(hints, '$.artist') IS NOT NULL",
    )
    .fetch_all(conn)
    .await?;
    let mut out: HashMap<String, HashSet<String>> = HashMap::new();
    for (album, artist) in rows {
        out.entry(album_key(&album)).or_default().insert(text_key(&artist));
    }
    Ok(out)
}

/// The albums here, by the key of their name; not the singles that only we call so.
async fn albums(conn: &mut SqliteConnection) -> Result<HashMap<String, Vec<Album>>> {
    let rows: Vec<Album> = sqlx::query_as(
        "SELECT r.id AS release, n.text AS name, p.artist_id AS artist, r.owned,
                r.hidden = 1 OR ifnull(g.primary_type, '') = 'single'
                  OR ifnull(r.tag_key LIKE '%' || char(31) || '%' || char(31) || 'other', 0)
                  OR EXISTS (SELECT 1 FROM release o WHERE o.tag_key = r.tag_key || char(31) || 'other') AS unfit,
                g.secondary_types AS types, (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) AS songs
           FROM release r JOIN release_group g ON g.id = r.release_group_id
           JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
           JOIN artist_credit_part p ON p.credit_id = r.credit_id AND p.position = 0
          WHERE r.tag_key IS NULL OR r.tag_key NOT LIKE '%' || char(31) || '%' || char(31) || 'single'
          ORDER BY r.id",
    )
    .fetch_all(conn)
    .await?;
    let mut out: HashMap<String, Vec<Album>> = HashMap::new();
    for a in rows {
        out.entry(album_key(&a.name)).or_default().push(a);
    }
    Ok(out)
}

/// Which songs go where.
async fn plan(conn: &mut SqliteConnection) -> Result<Vec<Move>> {
    let songs = lone_songs(&mut *conn).await?;
    if songs.is_empty() {
        return Ok(Vec::new());
    }
    let said = said(&mut *conn).await?;
    let named: Vec<(Lone, String, i64)> = songs
        .into_iter()
        .filter_map(|song| {
            let (album, witnesses) = album_said(&Name::of(&song.title, &song.who), said.get(&song.recording)?)?;
            let album = album.to_owned();
            Some((song, album, witnesses))
        })
        .collect();
    if named.is_empty() {
        return Ok(Vec::new());
    }
    let (here, artists) = (albums(&mut *conn).await?, artists_said(&mut *conn).await?);
    // Two songs may spell a new album differently.
    let mut new: HashMap<(i64, String), String> = HashMap::new();
    // Two recordings of one song don't both go on it.
    let mut together = HashSet::new();
    let mut witnesses: HashMap<(i64, String), i64> = HashMap::new();
    let mut out = Vec::new();
    for (song, name, says) in named {
        let key = album_key(&name);
        let own: Vec<&Album> = here.get(&key).into_iter().flatten().filter(|a| a.artist == song.artist).collect();
        let onto = if own.is_empty() {
            let who = text_key(&song.who);
            let is_shared = artists.get(&key).is_some_and(|all| all.iter().any(|a| !is_one_artist(a, &who)));
            if is_shared || here.contains_key(&key) {
                continue;
            }
            let name = new.entry((song.artist, key.clone())).or_insert(name).clone();
            Onto::New { name, artist: song.who.clone() }
        } else {
            let best = own.into_iter().filter(|a| a.is_fit()).max_by_key(|a| (a.owned, a.name == name, a.songs));
            let Some(best) = best else { continue };
            if !takes(&mut *conn, best.release, &song).await? {
                continue;
            }
            Onto::Here(best.release)
        };
        if together.insert((song.artist, key.clone(), Title::parse(&song.title).core_key().into_string())) {
            *witnesses.entry((song.artist, key)).or_default() += says;
            out.push(Move { song, onto });
        }
    }
    out.retain(|m| match &m.onto {
        Onto::Here(_) => true,
        Onto::New { name, .. } => witnesses.get(&(m.song.artist, album_key(name))).is_some_and(|n| *n >= WITNESSES),
    });
    Ok(out)
}

/// Whether an album lacks the song, and the list kept of it, if any, has it.
async fn takes(conn: &mut SqliteConnection, release: i64, song: &Lone) -> Result<bool> {
    let titles: Vec<String> =
        sqlx::query_scalar("SELECT title FROM track WHERE release_id = ?").bind(release).fetch_all(&mut *conn).await?;
    if titles.iter().any(|t| same_title(t, &song.title)) {
        return Ok(false);
    }
    let kept: Option<String> =
        sqlx::query_scalar("SELECT songs FROM album_list WHERE release_id = ? AND songs IS NOT NULL")
            .bind(release)
            .fetch_optional(conn)
            .await?;
    let list: Vec<ListedSong> = kept.and_then(|k| serde_json::from_str(&k).ok()).unwrap_or_default();
    let ms = song.ms.and_then(|ms| u64::try_from(ms).ok());
    Ok(list.is_empty()
        || list.iter().any(|l| {
            same_title(&l.title, &song.title) && l.ms.zip(ms).is_none_or(|(a, b)| a.abs_diff(b) <= SAME_SONG_MS)
        }))
}

impl Store {
    /// Put the streamed songs that stand alone on the albums their listens name (see the module docs).
    /// Returns how many moved.
    pub async fn place_heard_albums(&self) -> Result<usize> {
        let any = {
            let mut conn = self.reader().acquire().await?;
            !plan(&mut conn).await?.is_empty()
        };
        // Usually there is nothing new: the writer isn't held to find that out.
        if !any {
            return Ok(0);
        }
        let mut tx = self.write().await?;
        let mut moved = 0;
        let moves = plan(tx.conn()).await?;
        for m in &moves {
            moved += usize::from(tx.move_to_heard(m).await?);
        }
        if moved == 0 {
            return Ok(0);
        }
        tx.settle_library().await?;
        tx.commit().await?;
        Ok(moved)
    }
}

impl WriteTx {
    async fn move_to_heard(&mut self, m: &Move) -> Result<bool> {
        let Some(row) = self.rows_to_number(m.song.release).await?.into_iter().find(|r| r.id == m.song.track) else {
            return Ok(false);
        };
        let release = match &m.onto {
            Onto::Here(id) => Id::from_raw(*id),
            Onto::New { name, artist } => {
                // Which of two artists of one name, the text doesn't say.
                if self.has_namesakes(artist).await? {
                    return Ok(false);
                }
                let artists = vec![TagArtist { name: artist.clone(), join: String::new(), mbid: None }];
                let mut facts: TagFacts = single(name, artists);
                facts.edition.primary_type = None;
                self.resolve_release(&facts, None, release_key(&facts)).await?
            }
        };
        let mut steps: Vec<Step> = Vec::new();
        if !self.stands_on(&row, release, 1, &mut steps).await? {
            return Ok(false);
        }
        self.drop_empty_disc(row.medium, &mut steps).await?;
        self.keep_picture(m.song.release, release).await?;
        let why = Decision { actor: Actor::Auto, evidence: Vec::new(), confidence: None, scorer: None, features: None };
        // `releases`: the emptied single stays, hidden, for the undo to put the song back.
        let payload = json!({"entity": "recording", "id": m.song.recording, "field": "release", "value": release.raw(),
            "track": m.song.track, "releases": [m.song.release, release.raw()], "from": "listens"});
        let undo = serde_json::to_string(&steps).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        self.write_event(&crate::library::public_id(), "set_override", &why.actor, &payload, &why, Some(&undo)).await?;
        for id in [Id::from_raw(m.song.release), release] {
            self.record(Change::Release { id, op: Op::Upsert });
        }
        self.record(Change::Assets { recording: Id::from_raw(m.song.recording) });
        Ok(true)
    }

    /// An album without a picture shows its song's, as the single did.
    async fn keep_picture(&mut self, from: i64, to: Id<Release>) -> Result<()> {
        sqlx::query(
            "INSERT OR IGNORE INTO release_image (release_id, image_hash, kind, source)
             SELECT ?2, i.image_hash, i.kind, i.source FROM release_image i
              WHERE i.release_id = ?1 AND NOT EXISTS (SELECT 1 FROM release_image o WHERE o.release_id = ?2)
                AND NOT EXISTS (SELECT 1 FROM release_group_image o JOIN release r ON r.release_group_id = o.release_group_id
                                 WHERE r.id = ?2)",
        )
        .bind(from)
        .bind(to.raw())
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether a song stands where it does only because its listens say so.
    pub(crate) async fn was_put_by_listens(&mut self, track: Id<Track>) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM event e JOIN track t ON t.id = ?1
                             WHERE e.kind = 'set_override' AND e.actor = 'auto' AND json_extract(e.payload, '$.track') = ?1
                               AND e.undone_by IS NULL AND json_extract(e.payload, '$.value') = t.release_id
                               AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'track' AND o.id = t.id))",
        )
        .bind(track.raw())
        .fetch_one(self.conn())
        .await?)
    }
}

#[cfg(test)]
#[path = "heard_album_tests.rs"]
mod tests;
