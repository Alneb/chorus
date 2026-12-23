//! Who wrote a song, as its files' tags say (`credit_role`), and the library by composer [G-119].

use chorus_domain::change::{Change, Op};
use chorus_domain::credit::AliasSource;
use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, Uid};

use crate::browse::{TrackRow, u32_of, uid_of};
use crate::{Result, Store, TagArtist, WriteTx};

/// A composer as listed, with how much of the library they wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerRow {
    pub uid: Uid<Artist>,
    pub name: String,
    pub songs: u32,
    pub albums: u32,
}

impl WriteTx {
    /// The composers a file names for `recording`. A file that names none only clears them when no
    /// other copy of the song could have named them.
    pub(crate) async fn set_composers(&mut self, recording: i64, composers: &[TagArtist]) -> Result<()> {
        if composers.is_empty() {
            let copies =
                sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM copy WHERE recording_id = ?"#, recording)
                    .fetch_one(self.conn())
                    .await?;
            if copies > 1 {
                return Ok(());
            }
        }
        let mut before: Vec<i64> = sqlx::query_scalar(
            "DELETE FROM credit_role WHERE recording_id = ? AND role = 'composer' AND source = 'file_tag'
             RETURNING artist_id",
        )
        .bind(recording)
        .fetch_all(self.conn())
        .await?;
        before.sort_unstable();
        let mut named = self.resolve_artists(composers, AliasSource::FileTag).await?;
        named.sort_unstable_by_key(|a| a.raw());
        named.dedup();
        if !named.iter().map(|a| a.raw()).eq(before) {
            self.record(Change::Recording { id: Id::from_raw(recording), op: Op::Upsert });
        }
        for artist in named {
            let artist = artist.raw();
            sqlx::query!(
                "INSERT INTO credit_role (artist_id, role, source, recording_id) VALUES (?, 'composer', 'file_tag', ?)",
                artist,
                recording
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }
}

impl Store {
    /// Everyone who wrote a song here, by name.
    pub async fn composers(&self) -> Result<Vec<ComposerRow>> {
        let rows = sqlx::query!(
            r#"SELECT a.uuid AS "uid!: String", al.text AS "name!: String",
                      COUNT(DISTINCT t.id) AS "songs!: i64", COUNT(DISTINCT t.release_id) AS "albums!: i64"
               FROM credit_role c
               JOIN artist a ON a.id = c.artist_id AND a.hidden = 0
               JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               JOIN recording rec ON rec.id = c.recording_id AND rec.hidden = 0 AND rec.owned = 1
               JOIN track t ON t.recording_id = rec.id
               JOIN release r ON r.id = t.release_id AND r.hidden = 0 AND r.owned = 1
               WHERE c.role = 'composer'
                 AND EXISTS (SELECT 1 FROM track_copy p WHERE p.track_id = t.id AND p.playable = 1)
               GROUP BY a.id ORDER BY al.sort_key COLLATE NOCASE, a.id"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(ComposerRow {
                    uid: uid_of("artist", r.uid)?,
                    name: r.name,
                    songs: u32_of(r.songs),
                    albums: u32_of(r.albums),
                })
            })
            .collect()
    }

    /// One page of the playable songs `composer` wrote, album by album in track order.
    pub async fn composer_tracks(&self, composer: Id<Artist>, limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        let composer = composer.raw();
        let songs = sqlx::query_scalar!(
            r#"SELECT DISTINCT t.id AS "id!: i64" FROM credit_role c JOIN track t ON t.recording_id = c.recording_id
               WHERE c.artist_id = ? AND c.role = 'composer'"#,
            composer
        )
        .fetch_all(self.reader())
        .await?;
        self.owned_in_order(&songs, limit, offset).await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::testutil::{add_file, artist, file, store};

    #[tokio::test]
    async fn a_composer_is_listed_with_their_songs_and_not_as_an_artist() {
        let (store, _dir) = store().await;
        let mut f = file("Satie/1.opus", "Vexations", 1, Codec::Opus);
        f.tags.artists = vec![artist("Some Pianist")];
        f.tags.album_artists = f.tags.artists.clone();
        f.tags.composers = vec![artist("Erik Satie"), artist("Erik Satie")];
        add_file(&store, &f).await;
        add_file(&store, &file("Other/1.opus", "Other", 1, Codec::Opus)).await;
        let all = store.composers().await.unwrap();
        assert_eq!(all.iter().map(|c| (c.name.as_str(), c.songs)).collect::<Vec<_>>(), [("Erik Satie", 1)]);
        let id: i64 = sqlx::query_scalar("SELECT artist_id FROM credit_role").fetch_one(store.reader()).await.unwrap();
        let songs = store.composer_tracks(chorus_domain::id::Id::from_raw(id), 10, 0).await.unwrap();
        assert_eq!(songs.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Vexations"]);
        assert!(store.artists().await.unwrap().iter().all(|a| a.name != "Erik Satie"));

        let told_of = async |entity: &str, f: &_| {
            let before: i64 =
                sqlx::query_scalar("SELECT ifnull(max(seq), 0) FROM change").fetch_one(store.reader()).await.unwrap();
            add_file(&store, f).await;
            let sql = "SELECT COUNT(*) FROM change WHERE seq > ? AND entity = ?";
            sqlx::query_scalar::<_, i64>(sql).bind(before).bind(entity).fetch_one(store.reader()).await.unwrap()
        };
        let told = async |f: &_| told_of("recording", f).await;
        assert_eq!(told(&f).await, 0, "the same composers");
        let mut twin = f.clone();
        twin.path = chorus_domain::path::LibPath::existing("Satie/again.opus").unwrap();
        assert_eq!(told_of("release", &twin).await, 1, "an album counts its songs' files");
        assert_eq!(told_of("release", &twin).await, 0, "the same file again");
        let mut tx = store.write().await.unwrap();
        tx.record_written_by(id).await.unwrap();
        assert_eq!(tx.pending_changes(), 1, "a composer who comes into sight is news of their songs");
        drop(tx);
        sqlx::query("DELETE FROM copy WHERE file_id = (SELECT id FROM file WHERE path LIKE '%again%')")
            .execute(&store.writer)
            .await
            .unwrap();
        f.tags.composers.clear();
        assert_eq!(told(&f).await, 1, "a song's page names who wrote it: devices hear of it");
        assert_eq!(store.composers().await.unwrap(), [], "the tag was taken out");
    }
}
