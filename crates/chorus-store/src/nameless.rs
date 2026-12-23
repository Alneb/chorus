//! Artists without a name. A name without a letter or a number ("!!!") had no key until 2026-12-23, the
//! table refused it, and the scan went on: every song of theirs made another artist whom no list shows.
//! Such rows get the name their credits print, and those of one name become one.

use std::collections::HashMap;

use chorus_domain::change::{Change, Op};
use chorus_domain::credit::AliasSource;
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use chorus_domain::key::NameKey;

use crate::merge::{Decision, MergeKind};
use crate::{Result, Store};

impl Store {
    /// Name the nameless; returns how many artists it was.
    pub async fn name_nameless_artists(&self) -> Result<u32> {
        let nameless = sqlx::query!(
            r#"SELECT a.id AS "id!: i64", a.mbid,
                      (SELECT p.credited_as FROM artist_credit_part p WHERE p.artist_id = a.id LIMIT 1) AS "name: String"
               FROM artist a WHERE NOT EXISTS (SELECT 1 FROM artist_alias n WHERE n.artist_id = a.id) ORDER BY a.id"#
        )
        .fetch_all(self.reader())
        .await?;
        if nameless.is_empty() {
            return Ok(0);
        }
        let mut done = 0;
        let mut tx = self.write().await?;
        // Two of one name with different MusicBrainz ids are two artists.
        let mut first: HashMap<(NameKey, Option<String>), i64> = HashMap::new();
        for artist in nameless {
            // One no credit names is swept with the next scan.
            let Some(name) = artist.name else { continue };
            let key = NameKey::artist(&name);
            if key.is_empty() {
                continue;
            }
            if let Some(&into) = first.get(&(key.clone(), artist.mbid.clone())) {
                let why = Decision::by_rule(vec![Evidence::Text { core: key.into_string() }], 1.0);
                tx.merge(MergeKind::Artist, artist.id, into, &why).await?;
            } else {
                tx.insert_artist_alias(artist.id, &name, AliasSource::FileTag, true).await?;
                tx.record(Change::Artist { id: Id::from_raw(artist.id), op: Op::Upsert });
                first.insert((key, artist.mbid), artist.id);
            }
            done += 1;
        }
        tx.settle_library().await?;
        tx.commit().await?;
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::testutil::{add_file, file, store};

    /// A band called "!!!" is one artist, and in the list.
    #[tokio::test]
    async fn an_artist_without_a_letter_has_a_name() {
        let (store, _dir) = store().await;
        for (n, title) in ["Pardon", "Hello", "???"].into_iter().enumerate() {
            let n = u32::try_from(n).unwrap() + 1;
            let mut song = file(&format!("Chk/{n}.opus"), title, n, Codec::Opus);
            for artist in song.tags.artists.iter_mut().chain(&mut song.tags.album_artists) {
                artist.name = if n == 3 { "+/-".into() } else { "!!!".into() };
            }
            add_file(&store, &song).await;
        }
        let names = async || {
            let artists = store.artists().await.unwrap();
            artists.into_iter().map(|a| a.name).collect::<Vec<_>>()
        };
        assert_eq!(names().await, ["!!!", "+/-"]);
        assert_eq!(store.name_nameless_artists().await.unwrap(), 0);

        // As a library scanned before has them.
        let mut tx = store.write().await.unwrap();
        for sql in [
            "INSERT INTO artist (uuid, created_at) VALUES ('0197f000-0000-7000-8000-000000000001', 1)",
            "UPDATE artist_credit_part SET artist_id = (SELECT max(id) FROM artist)
             WHERE credit_id = (SELECT credit_id FROM recording ORDER BY id LIMIT 1)",
            "DELETE FROM artist_alias",
        ] {
            sqlx::query(sql).execute(tx.conn()).await.unwrap();
        }
        tx.commit().await.unwrap();
        assert_eq!(names().await, [""; 0]);
        assert!(store.name_nameless_artists().await.unwrap() >= 2);
        assert_eq!(names().await, ["!!!", "+/-"]);
    }
}
