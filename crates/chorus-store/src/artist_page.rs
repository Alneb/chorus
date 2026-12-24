//! Which artist a page at YouTube Music is of. The service writes a name in the language it is asked in ("kensuke
//! ushio", "牛尾憲輔"), and the page stays the same: a name nobody has here is another one of the artist whose page it
//! is. A name somebody has is theirs, whatever the page, so that artists a person told apart stay apart.

use chorus_domain::credit::AliasSource;
use chorus_domain::key::NameKey;

use crate::{Result, WriteTx};

const NAMESPACE: &str = "ytmusic";

impl WriteTx {
    /// Learn from `(name, page)` of a song's artists: the page of an artist who has none, or another name of one whose
    /// page is known.
    pub async fn know_artist_pages(&mut self, artists: &[(String, String)]) -> Result<()> {
        for (name, page) in artists {
            let called: Vec<i64> =
                sqlx::query_scalar("SELECT DISTINCT artist_id FROM artist_alias WHERE key = ? LIMIT 2")
                    .bind(NameKey::artist(name).as_str())
                    .fetch_all(self.conn())
                    .await?;
            let of_page: Vec<i64> = sqlx::query_scalar(
                "SELECT DISTINCT artist_id FROM external_id
                  WHERE namespace = ? AND value = ? AND artist_id IS NOT NULL LIMIT 2",
            )
            .bind(NAMESPACE)
            .bind(page)
            .fetch_all(self.conn())
            .await?;
            match (&called[..], &of_page[..]) {
                ([], [artist]) => self.insert_artist_alias(*artist, name, AliasSource::Provider, false).await?,
                // With a page already, this one may be a namesake's.
                ([artist], []) => {
                    sqlx::query(
                        "INSERT INTO external_id (namespace, value, source, artist_id) SELECT ?1, ?2, 'provider', ?3
                          WHERE NOT EXISTS (SELECT 1 FROM external_id WHERE artist_id = ?3 AND namespace = ?1)",
                    )
                    .bind(NAMESPACE)
                    .bind(page)
                    .bind(artist)
                    .execute(self.conn())
                    .await?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::stream::{ProviderId, StreamRef};
    use chorus_domain::time::DurationMs;

    use crate::testutil::{artist, store};
    use crate::{NewStream, Store, TrackPlace};

    /// A song found at the service, placed as `Discover` does. How many artists there are then.
    async fn found(store: &Store, id: &str, who: &str, page: &str) -> i64 {
        let song = NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, id).unwrap(),
            title: format!("Song {id}"),
            artists: vec![artist(who)],
            album: None,
            year: None,
            duration: Some(DurationMs(119_000)),
            place: TrackPlace::default(),
        };
        let pages = [(who.to_owned(), page.to_owned())];
        let mut tx = store.write().await.unwrap();
        tx.know_artist_pages(&pages).await.unwrap();
        tx.materialise_stream(&song).await.unwrap();
        tx.know_artist_pages(&pages).await.unwrap();
        tx.commit().await.unwrap();
        sqlx::query_scalar("SELECT COUNT(*) FROM artist").fetch_one(store.reader()).await.unwrap()
    }

    #[tokio::test]
    async fn an_artist_told_in_another_script_is_known_by_the_page() {
        let (store, _dir) = store().await;
        assert_eq!(found(&store, "3coZho08LJ4", "kensuke ushio", "UCushio").await, 1);
        assert_eq!(found(&store, "Auk6Q8zcNwo", "牛尾憲輔", "UCushio").await, 1, "one artist, two names");
        assert_eq!(store.artist_names("牛尾憲輔").await.unwrap().len(), 2);
        let shown: String = sqlx::query_scalar("SELECT text FROM artist_alias WHERE is_primary = 1")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(shown, "kensuke ushio", "the name of before stays the one shown");
        assert_eq!(found(&store, "tIOBLlehkpA", "久石譲", "UChisaishi").await, 2, "another page, another artist");
        // A name that is here is theirs, even with somebody else's page.
        assert_eq!(found(&store, "aIOBLlehkpA", "久石譲", "UCushio").await, 2);
        assert_eq!(store.artist_names("久石譲").await.unwrap(), ["久石譲"]);
    }
}
