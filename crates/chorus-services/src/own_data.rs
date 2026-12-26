//! What is somebody's own, to take away: their listening history, their playlists and what they love, as one ZIP that
//! other programs and another chorus read. No music, no keys, nothing of anybody else.
//!
//! * `listens/<year>.jsonl`: ListenBrainz's own export format, one listen a line.
//! * `playlists/<name>.xspf` and `.csv`: the same list twice, for players and for converters.
//! * `loved-songs.csv`, `loved-albums.csv`, `loved-artists.csv`.
//!
//! The history is read while it is sent, a page at a time: it may be hundreds of thousands of listens.

use std::collections::HashSet;
use std::io::{self, Write};

use chorus_domain::id::UserId;
use chorus_domain::like::Feeling;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::StreamRef;
use chorus_domain::time::UnixMs;
use chorus_store::{EntryFacts, ListenRange, Store, StoreError, StoredListen};
use chrono::{DateTime, Datelike, SecondsFormat};
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::archive::{Pieces, free, sent};
use crate::error::ServiceError;
use crate::playlist_files::{Doc, DocEntry, Format, write};
use crate::services::Services;

/// The archive's name.
pub const NAME: &str = "chorus-data";
/// Listens read at once.
const PAGE: u32 = 5_000;
const README: &str = "Your data out of chorus.

listens/       what you listened to, one file a year, in the format of ListenBrainz's own export
playlists/     your playlists, each as .xspf (for music players) and as .csv (for services that convert playlists)
loved-*.csv    the songs, albums and artists you love

Another chorus takes the whole archive: Playlists, New playlist, Import playlists.
";

/// Everything but the history, which is read when its turn comes.
#[derive(Debug, Clone)]
pub struct OwnData {
    store: Store,
    user: UserId,
    files: Vec<(String, String)>,
}

impl Services<'_> {
    /// All of what is this person's own, to take away.
    ///
    /// # Errors
    /// The store couldn't be read.
    pub async fn own_data(self, user: UserId) -> Result<OwnData, ServiceError> {
        Ok(OwnData::of(self.store, user).await?)
    }
}

impl OwnData {
    async fn of(store: &Store, user: UserId) -> Result<Self, StoreError> {
        let mut files = vec![("README.txt".to_owned(), README.to_owned())];
        let mut taken = HashSet::new();
        for p in store.playlists(user).await?.into_iter().filter(|p| p.owner == user) {
            let entries = store.playlist_entries(user, p.id).await?;
            let songs: Vec<_> = entries.iter().filter_map(|e| e.matched.recording()).collect();
            let facts = store.entry_facts(&songs).await?;
            let entry = |e: &chorus_store::EntryRow| DocEntry {
                hints: named(&e.hints, e.matched.recording().and_then(|r| facts.get(&r))),
                added_at: Some(e.added_at),
                ..DocEntry::default()
            };
            let doc =
                Doc { title: Some(p.name.clone()), entries: entries.iter().map(entry).collect(), ..Doc::default() };
            let name = free(&mut taken, &p.name, "");
            files.push((format!("playlists/{name}.xspf"), write(Format::Xspf, &doc)));
            files.push((
                format!("playlists/{name}.csv"),
                songs_table(doc.entries.iter().map(|e| (&e.hints, e.added_at)))?,
            ));
        }
        let loved: Vec<_> =
            store.likes(user, u32::MAX).await?.into_iter().filter(|l| l.feeling == Feeling::Love).collect();
        let songs: Vec<_> = loved.iter().filter_map(|l| l.recording).collect();
        let facts = store.entry_facts(&songs).await?;
        let loved: Vec<_> = loved
            .into_iter()
            .map(|l| {
                let said = EntryHints {
                    title: l.title,
                    artist: l.artist,
                    album: l.release,
                    recording_mbid: l.recording_mbid.map(|m| m.to_string()),
                    ..EntryHints::default()
                };
                (named(&said, l.recording.and_then(|r| facts.get(&r))), Some(l.updated_at))
            })
            .collect();
        files.push(("loved-songs.csv".into(), songs_table(loved.iter().map(|(h, at)| (h, *at)))?));
        let (albums, artists): (Vec<_>, Vec<_>) =
            store.starred_names(user).await?.into_iter().partition(|(album, _, _)| album.is_some());
        let rows = albums.into_iter().map(|(album, artist, at)| [album.unwrap_or_default(), artist, when(at)]);
        files.push(("loved-albums.csv".into(), table(["Album", "Album artist", "Loved at"], rows)?));
        let rows = artists.into_iter().map(|(_, artist, at)| [artist, when(at)]);
        files.push(("loved-artists.csv".into(), table(["Artist", "Loved at"], rows)?));
        Ok(Self { store: store.clone(), user, files })
    }

    /// Its bytes, made as they are taken. Nobody taking them any more ends it.
    pub fn send(self) -> mpsc::Receiver<io::Result<Vec<u8>>> {
        sent(NAME.to_owned(), move |to| self.write(to))
    }

    #[cfg(feature = "http")]
    pub fn answer(self) -> axum::response::Response {
        crate::archive::http::saved(NAME, self.send())
    }

    fn write(&self, to: Pieces) -> io::Result<()> {
        let mut zip = ZipWriter::new_stream(to);
        let how = SimpleFileOptions::default();
        for (name, text) in &self.files {
            zip.start_file(name, how)?;
            zip.write_all(text.as_bytes())?;
        }
        let (mut before, mut year) = (None, None);
        let mut last: Vec<_> = Vec::new();
        loop {
            // The next page begins with what shares its last moment with this one, or that would be lost.
            let range = before.map_or(ListenRange::Latest, |at: UnixMs| ListenRange::Before(UnixMs(at.0 + 1)));
            let page = Handle::current()
                .block_on(self.store.recent_listens(self.user, range, PAGE))
                .map_err(io::Error::other)?;
            let new: Vec<_> = page.iter().filter(|l| !last.contains(&l.id)).collect();
            let Some(end) = new.last().map(|l| l.at) else { break };
            for l in new {
                let of = moment(l.at).map_or(1970, |at| at.year());
                if year != Some(of) {
                    zip.start_file(format!("listens/{of}.jsonl"), how.large_file(true))?;
                    year = Some(of);
                }
                writeln!(zip, "{}", listen(l))?;
            }
            last = page.iter().filter(|l| l.at == end).map(|l| l.id).collect();
            before = Some(end);
        }
        zip.finish()?.into_inner().flush()
    }
}

/// What a song is called here, or was when it was added. Where its file lies is nobody's business elsewhere.
fn named(said: &EntryHints, facts: Option<&EntryFacts>) -> EntryHints {
    let mut h = said.clone();
    h.location.take_if(|at| !at.contains("://"));
    if let Some(f) = facts {
        h.title = f.title.clone().or(h.title);
        h.artist = f.artist.clone().or(h.artist);
        h.album = f.album.clone().or(h.album);
        h.duration_ms = f.duration_ms.or(h.duration_ms);
        h.recording_mbid = h.recording_mbid.or_else(|| f.mbid.clone());
        h.isrc = h.isrc.or_else(|| f.isrc.clone());
        h.location = h.location.or_else(|| f.stream.as_ref().map(StreamRef::location));
    }
    h
}

fn songs_table<'a>(songs: impl Iterator<Item = (&'a EntryHints, Option<UnixMs>)>) -> Result<String, StoreError> {
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    let rows = songs.map(|(h, at)| {
        [
            text(&h.title),
            text(&h.artist),
            text(&h.album),
            text(&h.isrc),
            text(&h.location),
            at.map(when).unwrap_or_default(),
        ]
    });
    table(["Track name", "Artist name", "Album", "ISRC", "Link", "Added at"], rows)
}

fn table<const N: usize>(headings: [&str; N], rows: impl Iterator<Item = [String; N]>) -> Result<String, StoreError> {
    let broken = |e: String| StoreError::Refused(e);
    let mut out = ::csv::Writer::from_writer(Vec::new());
    out.write_record(headings).map_err(|e| broken(e.to_string()))?;
    for row in rows {
        out.write_record(row).map_err(|e| broken(e.to_string()))?;
    }
    let bytes = out.into_inner().map_err(|e| broken(e.to_string()))?;
    String::from_utf8(bytes).map_err(|e| broken(e.to_string()))
}

fn moment(at: UnixMs) -> Option<DateTime<chrono::Utc>> {
    DateTime::from_timestamp_millis(at.0)
}

fn when(at: UnixMs) -> String {
    moment(at).map(|t| t.to_rfc3339_opts(SecondsFormat::Secs, true)).unwrap_or_default()
}

/// A line of ListenBrainz's export.
fn listen(l: &StoredListen) -> Value {
    let t = &l.text;
    let mut info = Map::new();
    let mut say = |name: &str, v: Option<Value>| {
        if let Some(v) = v {
            info.insert(name.to_owned(), v);
        }
    };
    say("duration_ms", t.duration.map(|d| json!(d.0)));
    say("tracknumber", t.track_number.map(|n| json!(n)));
    say("recording_mbid", t.recording_mbid.map(|m| json!(m.to_string())));
    say("release_mbid", t.release_mbid.map(|m| json!(m.to_string())));
    let artists: Vec<_> = t.artist_mbids.iter().map(ToString::to_string).collect();
    say("artist_mbids", (!artists.is_empty()).then(|| json!(artists)));
    say("isrc", t.isrc.as_ref().map(|i| json!(i.as_str())));
    say("media_player", t.client.as_ref().map(|c| json!(c)));
    say("origin_url", t.page.as_ref().map(|p| json!(p)));
    say("music_service_name", t.service.as_ref().map(|s| json!(s)));
    json!({
        "listened_at": l.at.0.div_euclid(1000),
        "track_metadata": {
            "artist_name": t.artist(),
            "track_name": t.title(),
            "release_name": t.release(),
            "additional_info": info,
        },
    })
}

#[cfg(test)]
mod tests {
    use chorus_domain::listen::{ImportFormat, ListenOrigin, ListenText, NewListen};
    use chorus_domain::playlist::EntryMatch;
    use chorus_domain::user::UserName;
    use chorus_store::testutil::{owner, store};
    use chorus_store::{NewEntry, Place};

    use super::*;
    use crate::playlist_files::exports::{found, history_in};

    /// All of it comes out, nothing of anybody else, and another chorus reads it back.
    #[tokio::test]
    async fn what_is_taken_away_can_be_brought_back() {
        let (store, dir) = store().await;
        let me = owner(&store).await;
        let mut tx = store.write().await.unwrap();
        let other = tx.create_user(&UserName::parse("other").unwrap(), false).await.unwrap();
        // More of one moment than a page would end between, over two years.
        let at = |i: i64| UnixMs(1_703_980_800_000 + i / 3 * 60_000);
        let listens = i64::from(PAGE) + 500;
        for (user, i) in (0..listens).map(|i| (me, i)).chain([(other, 0)]) {
            let text = ListenText::new("A \"Band\", quoted", &format!("Song {i}"), None).unwrap();
            let source = chorus_domain::listen::ImportSource::Maloja;
            let l = NewListen { user, at: at(i), text, origin: ListenOrigin::Imported { source }, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        let song = |title: &str| NewEntry {
            matched: EntryMatch::Unresolved,
            hints: EntryHints {
                title: Some(title.into()),
                artist: Some("A Band".into()),
                location: Some("Sync/A Band/1.flac".into()),
                ..EntryHints::default()
            },
        };
        let mine = tx.create_playlist(me, None, "Night, bus").await.unwrap();
        tx.add_playlist_entries(me, mine, Place::End, &[song("One"), song("Two")]).await.unwrap();
        let theirs = tx.create_playlist(other, None, "Not mine").await.unwrap();
        tx.add_playlist_entries(other, theirs, Place::End, &[song("Three")]).await.unwrap();
        tx.commit().await.unwrap();

        let mut bytes = Vec::new();
        let mut pieces = OwnData::of(&store, me).await.unwrap().send();
        while let Some(piece) = pieces.recv().await {
            bytes.extend(piece.unwrap());
        }
        let path = dir.path().join("chorus-data.zip");
        std::fs::write(&path, &bytes).unwrap();

        let lists = found("chorus-data.zip", &path).unwrap();
        let named: Vec<_> = lists.iter().map(|l| (l.name.as_str(), l.doc.entries.len())).collect();
        assert_eq!(named, [("Night, bus", 2)], "once, though in two formats");
        assert_eq!(lists[0].doc.entries[0].hints.title.as_deref(), Some("One"));
        assert_eq!(lists[0].doc.entries[0].hints.location, None, "no path of this server");
        assert_eq!(history_in("chorus-data.zip", &path), Some(ImportFormat::ListenBrainz));
        let mut titles = HashSet::new();
        let r = chorus_providers::import::listenbrainz::parse_path(&path, &mut |l| {
            assert_eq!(l.artist, "A \"Band\", quoted");
            assert!(titles.insert(l.title), "each once");
        })
        .unwrap();
        assert_eq!((r.rows, r.listens), (listens.unsigned_abs(), listens.unsigned_abs()));
        let zip = zip::ZipArchive::new(io::Cursor::new(bytes)).unwrap();
        for name in ["listens/2023.jsonl", "listens/2024.jsonl", "playlists/Night, bus.csv", "loved-songs.csv"] {
            assert!(zip.index_for_name(name).is_some(), "{name}");
        }
    }
}
