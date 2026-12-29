//! What still lacks a picture (docs/design/COVER-ART.md): the editions, streams and artists to ask the sources
//! about, the most wanted first, and whether a question is due again.

use chorus_domain::entity::{Artist, Release, ReleaseGroup};
use chorus_domain::id::Id;
use chorus_domain::source::Source;
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_metadata::model::EntityKind;

use crate::{Result, Store};

/// A release with no fetched picture, and its MusicBrainz ids to ask by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseToPicture {
    pub release: Id<Release>,
    pub group: Id<ReleaseGroup>,
    pub release_mbid: Option<String>,
    pub group_mbid: Option<String>,
    /// The catalogue's Spotify id of one of its songs: its album's picture is the last resort.
    pub catalogue_track: Option<String>,
}

/// An edition that only streams and has no picture, and a stream of it to ask by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamToPicture {
    pub release: Id<Release>,
    pub stream: StreamRef,
    /// The search rows it was chosen from, as JSON, with their pictures' addresses.
    pub others: Option<String>,
}

/// An artist with no picture, and the ids to ask by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistToPicture {
    pub artist: Id<Artist>,
    pub mbid: Option<String>,
    pub wikidata: Option<String>,
    pub name: String,
    /// Songs of theirs whose place in the catalogue is sure, a few: each names its artists there.
    pub songs: Vec<String>,
}

/// An artist with no picture, and what tells them from a namesake: the titles of their songs and albums here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacelessArtist {
    pub artist: Id<Artist>,
    pub name: String,
    pub titles: Vec<String>,
}

/// The key a service's artist page is asked under, for [`WriteTx::put_lookup`].
pub fn face_key(artist: Id<Artist>) -> String {
    format!("face:{}", artist.raw())
}

impl Store {
    /// Whether a question may be asked now: never asked, or due again. A picture found before but
    /// no longer kept counts as due (only what has none is asked about).
    pub async fn lookup_due(&self, source: Source, key: &str) -> Result<bool> {
        let (source, now) = (source.as_str(), crate::now().0);
        let waiting = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!: i64" FROM lookup_cache
               WHERE source = ? AND query_key = ? AND outcome = 'not_found' AND check_again_at > ?"#,
            source,
            key,
            now
        )
        .fetch_one(self.reader())
        .await?;
        Ok(waiting == 0)
    }

    /// Editions matched with MusicBrainz (themselves or their album) or with a catalogue song that
    /// no fetched picture stands for. Whether one has a cover of its own (in its files, in its folder) is the caller's check.
    pub async fn releases_to_picture(&self) -> Result<Vec<ReleaseToPicture>> {
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", r.release_group_id AS "group!: i64",
                      (SELECT l.external_id FROM source_link l WHERE l.release_id = r.id AND l.source = 'musicbrainz'
                          AND l.kind = 'release' AND l.state = 'linked' ORDER BY l.id LIMIT 1) AS "release_mbid?: String",
                      (SELECT l.external_id FROM source_link l WHERE l.release_group_id = r.release_group_id
                          AND l.source = 'musicbrainz' AND l.kind = 'release_group' AND l.state = 'linked'
                          ORDER BY l.id LIMIT 1) AS "group_mbid?: String",
                      (SELECT l.external_id FROM track t JOIN source_link l ON l.recording_id = t.recording_id
                          AND l.source = 'catalogue' AND l.kind = 'track' AND l.state = 'linked'
                          WHERE t.release_id = r.id ORDER BY t.id LIMIT 1) AS "catalogue_track?: String"
               FROM release r
               WHERE r.hidden = 0
                 AND NOT EXISTS (SELECT 1 FROM release_image i WHERE i.release_id = r.id)
                 AND NOT EXISTS (SELECT 1 FROM release_group_image i WHERE i.release_group_id = r.release_group_id)
               ORDER BY r.id"#
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter(|r| r.release_mbid.is_some() || r.group_mbid.is_some() || r.catalogue_track.is_some())
            .map(|r| ReleaseToPicture {
                release: Id::from_raw(r.id),
                group: Id::from_raw(r.group),
                release_mbid: r.release_mbid,
                group_mbid: r.group_mbid,
                catalogue_track: r.catalogue_track,
            })
            .collect())
    }

    /// The streams of editions that have no picture and no file, the newest edition first. A song that got a
    /// new place (its title read again, taken out of an album it isn't of) left its picture behind.
    pub async fn streams_to_picture(&self) -> Result<Vec<StreamToPicture>> {
        let rows = sqlx::query!(
            r#"SELECT r.id AS "release!: i64", c.provider AS "provider!: String", c.provider_ref AS "key!: String",
                      COALESCE((SELECT g.others FROM text_guess g WHERE g.recording_id = c.recording_id LIMIT 1),
                               (SELECT g.others FROM entry_guess g WHERE g.recording_id = c.recording_id LIMIT 1)) AS "others?: String"
               FROM release r JOIN track t ON t.release_id = r.id
               JOIN copy c ON c.track_id = t.id AND c.kind = 'remote' AND c.status = 'present'
               WHERE r.hidden = 0 AND r.owned = 0
                 AND NOT EXISTS (SELECT 1 FROM release_image i WHERE i.release_id = r.id)
                 AND NOT EXISTS (SELECT 1 FROM release_group_image i WHERE i.release_group_id = r.release_group_id)
               ORDER BY r.id DESC, c.id"#
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let stream = StreamRef::parse(ProviderId::parse(&r.provider)?, &r.key).ok()?;
                Some(StreamToPicture { release: Id::from_raw(r.release), stream, others: r.others })
            })
            .collect())
    }

    /// Artists without a picture that `source` wasn't asked about lately ([`face_key`]), the last heard first. Nobody
    /// who only wrote or produced a song: a name alone finds too many.
    pub async fn faceless_artists(&self, source: Source, limit: u32) -> Result<Vec<FacelessArtist>> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT f.id, f.name,
                    (SELECT json_group_array(t.title) FROM (
                        SELECT x.text AS title FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
                        JOIN release_alias x ON x.release_id = r.id AND x.is_primary = 1 WHERE p.artist_id = f.id
                        UNION
                        SELECT x.text FROM artist_credit_part p JOIN recording r ON r.credit_id = p.credit_id
                        JOIN recording_alias x ON x.recording_id = r.id AND x.is_primary = 1 WHERE p.artist_id = f.id) t)
             FROM (SELECT a.id, n.text AS name,
                          (SELECT max(l.listened_at) FROM artist_credit_part p JOIN recording r ON r.credit_id = p.credit_id
                           JOIN listen_link k ON k.recording_id = r.id
                           JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
                           WHERE p.artist_id = a.id) AS heard
                   FROM artist a JOIN artist_alias n ON n.artist_id = a.id AND n.is_primary = 1
                   WHERE a.hidden = 0 AND NOT EXISTS (SELECT 1 FROM artist_image i WHERE i.artist_id = a.id)
                     AND EXISTS (SELECT 1 FROM artist_credit_part p WHERE p.artist_id = a.id)
                     AND NOT EXISTS (SELECT 1 FROM lookup_cache c WHERE c.source = ?1 AND c.query_key = 'face:' || a.id
                                     AND c.outcome = 'not_found' AND c.check_again_at > ?2)
                   ORDER BY heard DESC, a.id DESC LIMIT ?3) f
             ORDER BY f.heard DESC, f.id DESC",
        )
        .bind(source.as_str())
        .bind(crate::now().0)
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, name, titles)| FacelessArtist {
                artist: Id::from_raw(id),
                name,
                titles: serde_json::from_str(&titles).unwrap_or_default(),
            })
            .collect())
    }

    /// Artists that have no picture and something to ask by: MusicBrainz or Wikidata knows them, or one of
    /// their songs is in the catalogue.
    pub async fn artists_to_picture(&self) -> Result<Vec<ArtistToPicture>> {
        type Row = (i64, Option<String>, Option<String>, String, Option<String>);
        let link = |source: &str| {
            format!(
                "(SELECT l.external_id FROM source_link l WHERE l.artist_id = a.id AND l.source = '{source}'
                    AND l.kind = 'artist' AND l.state = 'linked' ORDER BY l.id LIMIT 1)"
            )
        };
        let asked = format!(
            "SELECT a.id, {} AS mbid, {} AS wikidata, n.text,
                    (SELECT group_concat(s.external_id, ' ') FROM
                        (SELECT DISTINCT l.external_id FROM artist_credit_part p JOIN recording r ON r.credit_id = p.credit_id
                         JOIN source_link l ON l.recording_id = r.id AND l.source = 'catalogue' AND l.kind = 'track' AND l.state = 'linked'
                         WHERE p.artist_id = a.id ORDER BY 1 LIMIT 3) s) AS songs
             FROM artist a JOIN artist_alias n ON n.artist_id = a.id AND n.is_primary = 1
             WHERE a.hidden = 0 AND NOT EXISTS (SELECT 1 FROM artist_image i WHERE i.artist_id = a.id)
             ORDER BY a.id",
            link("musicbrainz"),
            link("wikidata")
        );
        let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(asked)).fetch_all(self.reader()).await?;
        Ok(rows
            .into_iter()
            .map(|(id, mbid, wikidata, name, songs)| ArtistToPicture {
                artist: Id::from_raw(id),
                mbid,
                wikidata,
                name,
                songs: songs.iter().flat_map(|s| s.split(' ')).map(str::to_owned).collect(),
            })
            .filter(|a| a.mbid.is_some() || a.wikidata.is_some() || !a.songs.is_empty())
            .collect())
    }

    /// Artists and albums whose current links name a Wikidata item they aren't linked to yet:
    /// what they are, and the link's value (`chorus_metadata::weblink`). An item a person refused
    /// for them is not named again; one only found by name gives way.
    pub async fn wikidata_named(&self, limit: u32) -> Result<Vec<(EntityKind, i64, String)>> {
        let limit = i64::from(limit);
        let rows = sqlx::query!(
            r#"SELECT c.artist_id AS "artist?: i64", c.release_group_id AS "group?: i64", MIN(c.value) AS "value!: String"
               FROM claim c
               WHERE c.field = 'link' AND c.superseded_at IS NULL AND c.value LIKE 'wikidata %'
                 AND (c.artist_id IS NOT NULL OR c.release_group_id IS NOT NULL)
                 AND NOT EXISTS (SELECT 1 FROM source_link l WHERE l.source = 'wikidata'
                       AND ((l.state = 'linked' AND l.method <> 'text') OR c.value LIKE '%/' || l.external_id)
                       AND (l.artist_id = c.artist_id OR l.release_group_id = c.release_group_id))
               GROUP BY c.artist_id, c.release_group_id
               ORDER BY c.artist_id, c.release_group_id LIMIT ?"#,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let artist = r.artist.map(|id| (EntityKind::Artist, id));
                let (kind, id) = artist.or_else(|| r.group.map(|id| (EntityKind::ReleaseGroup, id)))?;
                Some((kind, id, r.value))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;
    use crate::{NewPicture, PictureOf};

    #[tokio::test]
    async fn a_question_with_no_answer_waits() {
        let (store, _dir) = store().await;
        let due = async || store.lookup_due(Source::CoverArtArchive, "front:release:x").await.unwrap();
        assert!(due().await);
        let mut tx = store.write().await.unwrap();
        tx.put_lookup(Source::CoverArtArchive, "front:release:x", crate::LookupAnswer::NotFound).await.unwrap();
        tx.commit().await.unwrap();
        assert!(!due().await);
    }

    #[tokio::test]
    async fn a_streamed_edition_without_a_picture_is_asked_for_until_it_has_one() {
        let (store, _dir) = store().await;
        let stream: StreamRef = "youtube:4IJI6soiQhI".parse().unwrap();
        let new = crate::NewStream {
            stream: stream.clone(),
            title: "Touch Off".into(),
            artists: vec![crate::testutil::artist("UVERworld")],
            album: None,
            year: None,
            duration: None,
            place: crate::TrackPlace::default(),
            explicit: false,
        };
        let mut tx = store.write().await.unwrap();
        tx.materialise_stream(&new).await.unwrap();
        tx.commit().await.unwrap();
        let bare = store.streams_to_picture().await.unwrap();
        assert_eq!(bare.iter().map(|b| &b.stream).collect::<Vec<_>>(), [&stream]);
        let picture =
            NewPicture { hash: [1; 32], mime: "image/jpeg", size: None, page: None, credit: None, licence: None };
        let mut tx = store.write().await.unwrap();
        tx.put_picture(PictureOf::Release(bare[0].release), Source::YouTube, &picture).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.streams_to_picture().await.unwrap(), []);
    }

    /// Reading every claim for it took up to 24 s on a busy disk. The conditions are those of `wikidata_named`.
    #[tokio::test]
    async fn what_names_wikidata_is_found_by_its_index() {
        let (store, _dir) = store().await;
        assert_eq!(store.wikidata_named(5).await.unwrap(), []);
        let source = include_str!("picture_wanted.rs");
        let conditions = "WHERE c.field = 'link' AND c.superseded_at IS NULL AND c.value LIKE 'wikidata %'";
        assert!(source.matches(conditions).count() >= 2, "the query's conditions changed: change the index too");
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "EXPLAIN QUERY PLAN SELECT c.artist_id, c.release_group_id, MIN(c.value) FROM claim c {conditions}
              GROUP BY c.artist_id, c.release_group_id"
        )))
        .fetch_all(store.reader())
        .await
        .unwrap();
        assert!(plan.iter().any(|step| step.3.contains("claim_naming_wikidata")), "{plan:?}");
    }
}
