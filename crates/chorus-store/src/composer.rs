//! Who wrote a song and worked on it, as its files' tags say (`credit_role`), and the library by composer [G-119].

use std::collections::BTreeSet;

use chorus_domain::catalog::CreditRole;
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
    /// The people a file names for `recording`, by what they did. What it says nothing of is only cleared
    /// when no other copy of the song could have said it.
    pub(crate) async fn set_people(&mut self, recording: i64, people: &[(CreditRole, TagArtist)]) -> Result<()> {
        let copies: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM copy WHERE recording_id = ?")
            .bind(recording)
            .fetch_one(self.conn())
            .await?;
        let said: BTreeSet<&str> = people.iter().map(|(role, _)| role.as_str()).collect();
        let said = serde_json::Value::from_iter(said).to_string();
        let before: Vec<(String, i64)> = sqlx::query_as(
            "DELETE FROM credit_role WHERE recording_id = ?1 AND source = 'file_tag'
               AND (?2 <= 1 OR role IN (SELECT value FROM json_each(?3)))
             RETURNING role, artist_id",
        )
        .bind(recording)
        .bind(copies)
        .bind(said)
        .fetch_all(self.conn())
        .await?;
        let mut named: Vec<(&str, i64)> = Vec::with_capacity(people.len());
        for (role, who) in people {
            let artist = self.resolve_artists(std::slice::from_ref(who), AliasSource::FileTag).await?[0].raw();
            // In the tag's own order, each once.
            if !named.contains(&(role.as_str(), artist)) {
                named.push((role.as_str(), artist));
            }
        }
        let before: BTreeSet<(&str, i64)> = before.iter().map(|(role, artist)| (role.as_str(), *artist)).collect();
        if named.iter().copied().collect::<BTreeSet<_>>() != before {
            self.record(Change::Recording { id: Id::from_raw(recording), op: Op::Upsert });
        }
        for (role, artist) in named {
            sqlx::query("INSERT INTO credit_role (artist_id, role, source, recording_id) VALUES (?, ?, 'file_tag', ?)")
                .bind(artist)
                .bind(role)
                .bind(recording)
                .execute(self.conn())
                .await?;
        }
        Ok(())
    }
}

impl Store {
    /// Everyone who wrote a song here, by name.
    pub async fn composers(&self) -> Result<Vec<ComposerRow>> {
        let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
            "SELECT a.uuid, al.text,
                      COUNT(DISTINCT t.id), COUNT(DISTINCT t.release_id)
               FROM credit_role c
               JOIN artist a ON a.id = c.artist_id AND a.hidden = 0
               JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               JOIN recording rec ON rec.id = c.recording_id AND rec.hidden = 0 AND rec.owned = 1
               JOIN track t ON t.recording_id = rec.id
               JOIN release r ON r.id = t.release_id AND r.hidden = 0 AND r.owned = 1
               WHERE c.role = 'composer'
                 AND EXISTS (SELECT 1 FROM track_copy p WHERE p.track_id = t.id AND p.playable = 1)
               GROUP BY a.id ORDER BY ifnull(al.sorts_as, al.sort_key), a.id",
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(uid, name, songs, albums)| {
                Ok(ComposerRow { uid: uid_of("artist", uid)?, name, songs: u32_of(songs), albums: u32_of(albums) })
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
    use chorus_domain::catalog::CreditRole;

    use crate::testutil::{add_file, artist, file, store};

    #[tokio::test]
    async fn a_composer_is_listed_with_their_songs_and_not_as_an_artist() {
        let (store, _dir) = store().await;
        let mut f = file("Satie/1.opus", "Vexations", 1, Codec::Opus);
        f.tags.artists = vec![artist("Some Pianist")];
        f.tags.album_artists = f.tags.artists.clone();
        let wrote = |name| (CreditRole::Composer, artist(name));
        f.tags.people = vec![wrote("Erik Satie"), wrote("Erik Satie")];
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
        f.tags.people.clear();
        assert_eq!(told(&f).await, 1, "a song's page names who wrote it: devices hear of it");
        assert_eq!(store.composers().await.unwrap(), [], "the tag was taken out");
    }

    /// Another copy that says nothing of the producer leaves the one who is known.
    #[tokio::test]
    async fn everybody_a_file_names_is_kept_by_what_they_did() {
        let (store, _dir) = store().await;
        let mut f = file("Satie/1.opus", "Vexations", 1, Codec::Opus);
        f.tags.people = vec![
            (CreditRole::Composer, artist("Erik Satie")),
            (CreditRole::Producer, artist("Zoe")),
            (CreditRole::Producer, artist("Ann")),
        ];
        add_file(&store, &f).await;
        let mut twin = f.clone();
        twin.path = chorus_domain::path::LibPath::existing("Satie/again.opus").unwrap();
        twin.tags.people = vec![(CreditRole::Composer, artist("E. Satie"))];
        add_file(&store, &twin).await;
        let file: i64 = sqlx::query_scalar("SELECT min(id) FROM file").fetch_one(store.reader()).await.unwrap();
        let tags = store.library_tags(file).await.unwrap().unwrap();
        assert_eq!(tags.named(CreditRole::Producer).collect::<Vec<_>>(), ["Zoe", "Ann"], "in the file's order");
        assert_eq!(tags.named(CreditRole::Composer).collect::<Vec<_>>(), ["E. Satie"]);
        let composers = store.composers().await.unwrap();
        assert_eq!(
            composers.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["E. Satie"],
            "no producer among them"
        );
    }

    /// A file marked for it is read again by the next scan, once.
    #[tokio::test]
    async fn a_file_can_be_asked_to_be_read_again() {
        let (store, _dir) = store().await;
        let f = file("Satie/1.opus", "Vexations", 1, Codec::Opus);
        add_file(&store, &f).await;
        let known = async || {
            let dir = sqlx::query_scalar::<_, i64>("SELECT dir_id FROM file").fetch_one(store.reader()).await.unwrap();
            let all = store.fingerprints(chorus_domain::id::Id::from_raw(dir)).await.unwrap();
            all.into_values().next().unwrap().mtime
        };
        assert_eq!(known().await, f.mtime);
        sqlx::query("UPDATE file SET reread = 1").execute(&store.writer).await.unwrap();
        assert_ne!(known().await, f.mtime);
        add_file(&store, &f).await;
        assert_eq!(known().await, f.mtime);
    }
}
