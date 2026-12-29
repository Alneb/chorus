//! Which artist a page at YouTube Music is of. The service writes a name in the language it is asked in ("kensuke
//! ushio", "牛尾憲輔"), and the page stays the same: a name nobody has here is another one of the artist whose page it
//! is. A name somebody has is theirs, whatever the page, so that artists a person told apart stay apart.

use chorus_domain::credit::AliasSource;
use chorus_domain::id::ArtistId;
use chorus_domain::key::NameKey;
use sqlx::sqlite::SqliteConnection;

use crate::scrobble::corrupt;
use crate::{Result, Store, WriteTx};

const NAMESPACE: &str = "ytmusic";

/// The pages of every artist that has one.
pub(crate) async fn artist_pages(conn: &mut SqliteConnection) -> Result<Vec<(i64, String)>> {
    Ok(sqlx::query_as("SELECT artist_id, value FROM external_id WHERE namespace = ? AND artist_id IS NOT NULL")
        .bind(NAMESPACE)
        .fetch_all(conn)
        .await?)
}

/// The page of an artist, as a song of theirs told it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistsPage {
    pub page: String,
    /// They have files here. Their name may then be a namesake's, whose song told the page: it takes something of theirs
    /// on it to believe it.
    pub has_files: bool,
}

impl Store {
    pub async fn page_of_artist(&self, artist: ArtistId) -> Result<Option<ArtistsPage>> {
        let row: Option<(String, bool)> = sqlx::query_as(
            "SELECT x.value, EXISTS (SELECT 1 FROM artist_credit_part p JOIN recording r ON r.credit_id = p.credit_id
                                       JOIN copy c ON c.recording_id = r.id
                                      WHERE p.artist_id = x.artist_id AND c.file_id IS NOT NULL)
               FROM external_id x WHERE x.artist_id = ? AND x.namespace = ? ORDER BY x.id LIMIT 1",
        )
        .bind(artist.raw())
        .bind(NAMESPACE)
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|(page, has_files)| ArtistsPage { page, has_files }))
    }
}

/// Artists MusicBrainz could be asked about by their pages.
const UNKNOWN_WITH_PAGE: &str = "
    SELECT a.id, 'artist-channel:' || a.uuid,
           (SELECT json_group_array(x.value) FROM external_id x WHERE x.artist_id = a.id AND x.namespace = ?1)
      FROM artist a
     WHERE a.mbid IS NULL AND a.hidden = 0
       AND EXISTS (SELECT 1 FROM external_id x WHERE x.artist_id = a.id AND x.namespace = ?1)
       AND NOT EXISTS (SELECT 1 FROM source_link m WHERE m.artist_id = a.id AND m.source = 'musicbrainz'
                          AND m.state = 'linked' AND m.method <> 'text')
       AND NOT EXISTS (SELECT 1 FROM artist_credit_part p JOIN recording r ON r.credit_id = p.credit_id
                         JOIN copy c ON c.recording_id = r.id WHERE p.artist_id = a.id AND c.file_id IS NOT NULL)
       AND NOT EXISTS (SELECT 1 FROM lookup_cache c WHERE c.source = 'musicbrainz'
                          AND c.query_key = 'artist-channel:' || a.uuid AND c.outcome = 'not_found' AND c.check_again_at > ?2)
     ORDER BY a.id DESC LIMIT ?3";

/// An artist MusicBrainz's id isn't known of, with their pages at YouTube Music.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistWithPage {
    pub artist: ArtistId,
    /// The key to remember MusicBrainz's answer about them by ([`WriteTx::put_lookup`]).
    pub question: String,
    pub pages: Vec<String>,
}

impl Store {
    /// Artists that nothing but a guess says who they are at MusicBrainz, whose page a streamed song told, and whom it
    /// wasn't asked about by that for a while: the last that came first. None with files here ([`ArtistsPage`]).
    pub async fn artists_with_page(&self, limit: u32) -> Result<Vec<ArtistWithPage>> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(UNKNOWN_WITH_PAGE)
            .bind(NAMESPACE)
            .bind(crate::now().0)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?;
        rows.into_iter()
            .map(|(id, question, pages)| {
                let pages = serde_json::from_str(&pages).map_err(|_| corrupt("external_id", "value", pages))?;
                Ok(ArtistWithPage { artist: ArtistId::from_raw(id), question, pages })
            })
            .collect()
    }
}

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
                // One name here and the page of another: both have it then, and the next look at the artists says
                // whether they are one (`identify_artists.rs`).
                ([artist], of) if !of.contains(artist) => {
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
    use chorus_domain::id::Id;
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
            explicit: false,
        };
        let pages = [(who.to_owned(), page.to_owned())];
        let mut tx = store.write().await.unwrap();
        tx.know_artist_pages(&pages).await.unwrap();
        tx.materialise_stream(&song).await.unwrap();
        tx.know_artist_pages(&pages).await.unwrap();
        tx.commit().await.unwrap();
        sqlx::query_scalar("SELECT COUNT(*) FROM artist").fetch_one(store.reader()).await.unwrap()
    }

    /// Both were here before their pages were known.
    #[tokio::test]
    async fn two_artists_with_one_page_become_one() {
        let (store, _dir) = store().await;
        let old = |id: &str, who: &str| NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, id).unwrap(),
            title: format!("Song {id}"),
            artists: vec![artist(who)],
            album: None,
            year: None,
            duration: Some(DurationMs(200_000)),
            place: TrackPlace::default(),
            explicit: false,
        };
        let mut tx = store.write().await.unwrap();
        tx.materialise_stream(&old("aaaaaaaaaaa", "kensuke ushio")).await.unwrap();
        tx.materialise_stream(&old("bbbbbbbbbbb", "牛尾憲輔")).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(found(&store, "3coZho08LJ4", "kensuke ushio", "UCushio").await, 2);
        assert_eq!(found(&store, "Auk6Q8zcNwo", "牛尾憲輔", "UCushio").await, 2);
        let r = crate::identify::tests::identify(&store).await;
        assert_eq!((r.artists_merged, r.reviews_opened), (1, 0));
        assert_eq!(found(&store, "tIOBLlehkpA", "牛尾憲輔", "UCushio").await, 1, "and stay so");
    }

    #[tokio::test]
    async fn an_artist_told_in_another_script_is_known_by_the_page() {
        let (store, _dir) = store().await;
        assert_eq!(found(&store, "3coZho08LJ4", "kensuke ushio", "UCushio").await, 1);
        assert_eq!(found(&store, "Auk6Q8zcNwo", "牛尾憲輔", "UCushio").await, 1, "one artist, two names");
        assert_eq!(store.artist_names("牛尾憲輔").await.unwrap().len(), 2);
        let id: i64 = sqlx::query_scalar("SELECT id FROM artist").fetch_one(store.reader()).await.unwrap();
        let page = store.page_of_artist(Id::from_raw(id)).await.unwrap().unwrap();
        assert_eq!((page.page.as_str(), page.has_files), ("UCushio", false));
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
