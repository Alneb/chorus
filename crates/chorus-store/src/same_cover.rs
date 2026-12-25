//! One streamed album that stands there once per artist: a service names the artist of each song and
//! the album, not whose album it is, so a soundtrack of eleven artists came as eleven albums.
//!
//! Two of them are one when they have the same name and the very same picture, byte for byte, unless
//!
//! * somebody knows one of them: a file, a MusicBrainz id or a barcode is on it;
//! * the picture is on albums of many names, as a channel's own picture or a placeholder is;
//! * it is an upload that no album was named for (one song, called like its album);
//! * they have different songs at one place.
//!
//! The one with the most songs stays, with its artist. Each is a merge in the journal, so it can be
//! taken back, and is then never made again.

use std::collections::{BTreeMap, HashMap, HashSet};

use chorus_domain::matching::fold;
use chorus_metadata::rules::Evidence;
use serde::Deserialize;

use crate::identify::{IdentifyReport, subjects};
use crate::merge::{Decision, MergeKind, corrupt};
use crate::{Result, WriteTx};

const SURE: f64 = 0.9;
/// A picture on albums of more names than this says nothing of an album.
const NAMES: usize = 3;

#[derive(Debug, Clone, Deserialize)]
struct Song {
    recording: i64,
    disc: i64,
    number: Option<i64>,
    title: String,
}

#[derive(Debug, Clone)]
struct Pictured {
    id: i64,
    uuid: String,
    group: i64,
    group_uuid: String,
    songs: Vec<Song>,
}

impl Pictured {
    /// One song, called like its album: a stream whose service named none.
    fn is_upload(&self, name: &str) -> bool {
        matches!(self.songs.as_slice(), [one] if fold(&one.title) == name)
    }

    fn clashes(&self, other: &Self) -> bool {
        self.songs.iter().any(|a| {
            a.number.is_some()
                && other.songs.iter().any(|b| (a.disc, a.number) == (b.disc, b.number) && a.recording != b.recording)
        })
    }
}

/// An edition with a front picture: id, uuid, album, its uuid, title, picture, nobody knows it, its songs.
type Row = (i64, String, i64, String, String, Vec<u8>, bool, String);

impl WriteTx {
    /// Join the albums that are one by their name and picture.
    pub(crate) async fn join_by_cover(&mut self, report: &mut IdentifyReport) -> Result<()> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT r.id, r.uuid, g.id, g.uuid, a.text, i.image_hash,
                    r.owned = 0 AND r.mbid IS NULL AND g.mbid IS NULL AND r.barcode IS NULL AND r.disambiguation IS NULL,
                    (SELECT json_group_array(json_object('recording', t.recording_id, 'disc', m.position,
                                                         'number', t.position, 'title', t.title))
                     FROM track t JOIN medium m ON m.id = t.medium_id WHERE t.release_id = r.id)
             FROM release_image i JOIN release r ON r.id = i.release_id
             JOIN release_group g ON g.id = r.release_group_id
             JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
             WHERE i.kind = 'front' AND r.hidden = 0
             ORDER BY r.id",
        )
        .fetch_all(self.conn())
        .await?;
        let mut names: HashMap<Vec<u8>, HashSet<String>> = HashMap::new();
        let mut alike: BTreeMap<(Vec<u8>, String), Vec<Pictured>> = BTreeMap::new();
        for (id, uuid, group, group_uuid, title, picture, loose, songs) in rows {
            let name = fold(&title);
            if name.is_empty() {
                continue;
            }
            names.entry(picture.clone()).or_default().insert(name.clone());
            let songs: Vec<Song> = serde_json::from_str(&songs).map_err(|e| corrupt("track", &e))?;
            let one = Pictured { id, uuid, group, group_uuid, songs };
            if loose && !one.is_upload(&name) {
                alike.entry((picture, name)).or_default().push(one);
            }
        }
        alike.retain(|(picture, _), albums| {
            albums.len() > 1 && names.get(picture).is_some_and(|names| names.len() <= NAMES)
        });
        if alike.is_empty() {
            return Ok(());
        }
        let refused = self.refused_pairs().await?;
        // An edition with two pictures may be in two of these.
        let mut gone = HashSet::new();
        for mut albums in alike.into_values() {
            albums.retain(|a| !gone.contains(&a.id));
            albums.sort_by_key(|a| (std::cmp::Reverse(a.songs.len()), a.id));
            let mut albums = albums.into_iter();
            let Some(mut whole) = albums.next() else { continue };
            for part in albums {
                let no = refused.contains(&subjects(&part.uuid, &whole.uuid))
                    || refused.contains(&subjects(&part.group_uuid, &whole.group_uuid));
                // Two editions of one album are for `fragments.rs`.
                if no || part.group == whole.group || part.clashes(&whole) {
                    continue;
                }
                let why = Decision::by_rule(vec![Evidence::SameCover], SURE);
                self.merge(MergeKind::Release, part.id, whole.id, &why).await?;
                report.releases_merged += 1;
                gone.insert(part.id);
                whole.songs.extend(part.songs);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Id;
    use chorus_domain::source::Source;
    use chorus_domain::stream::{ProviderId, StreamRef};
    use chorus_domain::time::DurationMs;

    use crate::identify::tests::{count, identify};

    use crate::testutil::{artist, store};
    use crate::{NewPicture, NewStream, PictureOf, Store};

    /// A stream of `album` by `who`, whose album shows picture `n`.
    async fn streamed(store: &Store, key: &str, who: &str, title: &str, album: &str, n: u8) {
        let mut tx = store.write().await.unwrap();
        let song = NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, key).unwrap(),
            title: title.into(),
            artists: vec![artist(who)],
            album: Some(album.into()),
            year: None,
            duration: Some(DurationMs(200_000 + u64::from(key.as_bytes()[0]) * 1_000)),
            place: crate::TrackPlace::default(),
            explicit: false,
        };
        let track = tx.materialise_stream(&song).await.unwrap().track;
        let release: i64 = sqlx::query_scalar("SELECT release_id FROM track WHERE id = ?")
            .bind(track.raw())
            .fetch_one(tx.conn())
            .await
            .unwrap();
        let picture = NewPicture {
            hash: [n; 32],
            mime: "image/jpeg",
            size: Some((500, 500)),
            page: None,
            credit: None,
            licence: None,
        };
        tx.put_picture(PictureOf::Release(Id::from_raw(release)), Source::YouTubeMusic, &picture).await.unwrap();
        tx.commit().await.unwrap();
    }

    const ALBUMS: &str = "SELECT COUNT(*) FROM release_group";

    #[tokio::test]
    async fn a_soundtrack_of_several_artists_is_one_album_and_stays_apart_when_taken_back() {
        let (store, _dir) = store().await;
        streamed(&store, "aIOBLlehkpA", "Ana Ríos", "Marea", "The Tide (Soundtrack)", 1).await;
        streamed(&store, "bIOBLlehkpA", "Leo", "Harbour", "The Tide (Soundtrack)", 1).await;
        streamed(&store, "cIOBLlehkpA", "Leo", "Lighthouse", "The Tide (Soundtrack)", 1).await;
        assert_eq!(count(&store, ALBUMS).await, 2);
        assert_eq!(identify(&store).await.releases_merged, 1);
        assert_eq!(count(&store, ALBUMS).await, 1);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM track").await, 3, "no song is lost");
        assert_eq!(identify(&store).await.releases_merged, 0, "once");

        let event: i64 = sqlx::query_scalar("SELECT MAX(id) FROM event WHERE kind = 'merge'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &crate::merge::Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        identify(&store).await;
        assert_eq!(count(&store, ALBUMS).await, 2, "somebody said no");
    }

    #[tokio::test]
    async fn the_same_name_or_the_same_picture_alone_joins_nothing() {
        let (store, _dir) = store().await;
        // Two albums called the same, each with its cover.
        streamed(&store, "aIOBLlehkpA", "Ana Ríos", "Marea", "Best Of", 1).await;
        streamed(&store, "bIOBLlehkpA", "Leo", "Harbour", "Best Of", 2).await;
        // Two uploads called the same, with one channel's picture.
        streamed(&store, "cIOBLlehkpA", "Ana Ríos", "Intro", "Intro", 3).await;
        streamed(&store, "dIOBLlehkpA", "Leo", "Intro", "Intro", 3).await;
        // A picture that is on everything.
        streamed(&store, "eIOBLlehkpA", "Ana Ríos", "One", "Live", 4).await;
        streamed(&store, "fIOBLlehkpA", "Leo", "Two", "Live", 4).await;
        for (key, album) in [("gIOBLlehkpA", "Dawn"), ("hIOBLlehkpA", "Noon"), ("iIOBLlehkpA", "Dusk")] {
            streamed(&store, key, "Mara", &format!("Song of {album}"), album, 4).await;
        }
        let before = count(&store, ALBUMS).await;
        assert_eq!(identify(&store).await.releases_merged, 0);
        assert_eq!(count(&store, ALBUMS).await, before);
    }
}
