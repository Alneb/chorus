//! What a stream's service says of the song and the album it is on, kept as claims of the stream's row [G-307]
//! (docs/design/METADATA.md §8.2): the song's ISRC, a title the song isn't known by here (its name in another
//! language), and the year of the album.
//!
//! None of it decides anything while a file or a database says something. The ISRC is for `learnt_ids`, the title is
//! only shown among the sources, and the year is the last to date an album. Explicit marks have no field to go to.

use chorus_domain::id::Isrc;
use chorus_domain::matching::title_key;
use chorus_domain::release::PartialDate;
use chorus_domain::stream::StreamRef;
use chorus_domain::title::{Title, album_key};
use chorus_metadata::model::{EntityKind, FieldId, RecordKind, RecordRef, RecordingField, ReleaseField, Share, Source};
use serde_json::{Map, Value};

use crate::claim::{NewClaim, Origin};
use crate::{Result, StoreError, WriteTx};

/// A row of a stream's service, as far as it is about the music.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSays {
    pub stream: StreamRef,
    pub isrc: Option<Isrc>,
    /// The song's title as the label wrote it, never an upload's text.
    pub title: Option<String>,
    pub album: Option<String>,
    /// When `album` came out.
    pub year: Option<i32>,
}

impl WriteTx {
    /// Keep what `says` tells about the song its stream is of. What it leaves out stays as it was told before.
    /// Nothing for a stream that has no place here.
    pub async fn keep_stream_says(&mut self, says: &StreamSays) -> Result<()> {
        if says.isrc.is_none() && says.title.is_none() && says.year.is_none() {
            return Ok(());
        }
        let place: Option<(i64, Option<i64>)> = sqlx::query_as(
            "SELECT c.recording_id, t.release_id FROM copy c LEFT JOIN track t ON t.id = c.track_id
              WHERE c.provider = ? AND c.provider_ref = ? AND c.file_id IS NULL
              ORDER BY c.segment_start_ms IS NOT NULL, c.id LIMIT 1",
        )
        .bind(says.stream.provider().as_str())
        .bind(says.stream.key())
        .fetch_optional(self.conn())
        .await?;
        let Some((song, release)) = place else { return Ok(()) };
        let mut told: Vec<(FieldId, i64, String)> = Vec::new();
        if let Some(isrc) = &says.isrc {
            told.push((FieldId::Recording(RecordingField::Isrc), song, isrc.as_str().to_owned()));
        }
        if let Some(title) = says.title.as_deref().map(str::trim).filter(|t| !t.is_empty())
            && !self.is_called(song, title).await?
        {
            told.push((FieldId::Recording(RecordingField::Title), song, title.to_owned()));
        }
        if let (Some(release), Some(album), Some(year)) = (release, &says.album, says.year)
            && let Some(date) = PartialDate::year_only(year)
            && self.may_date(release, album, year).await?
        {
            told.push((FieldId::Release(ReleaseField::Date), release, date.to_string()));
        }
        if told.is_empty() {
            return Ok(());
        }
        self.put_stream_claims(&says.stream, (song, release), told).await
    }

    async fn put_stream_claims(
        &mut self,
        stream: &StreamRef,
        (song, release): (i64, Option<i64>),
        mut told: Vec<(FieldId, i64, String)>,
    ) -> Result<()> {
        let source = Source::from(stream.provider());
        let reference =
            RecordRef::new(source, RecordKind::StreamRow, stream.key()).map_err(|_| StoreError::NotFound("stream"))?;
        let row: Option<i64> =
            sqlx::query_scalar("SELECT id FROM source_record WHERE source = ? AND kind = ? AND external_id = ?")
                .bind(source.as_str())
                .bind(RecordKind::StreamRow.as_str())
                .bind(stream.key())
                .fetch_optional(self.conn())
                .await?;
        let before = match row {
            Some(row) => self.current_claims(Origin::Record(row)).await?,
            None => Vec::new(),
        };
        for (_, old) in before {
            // The stream may be another song's since. The year stays with the album it was told of.
            let still = match old.field.entity() {
                EntityKind::Recording => Some(song),
                _ => release.filter(|r| *r == old.entity),
            };
            if let Some(entity) = still.filter(|_| told.iter().all(|(field, ..)| *field != old.field)) {
                told.push((old.field, entity, old.value));
            }
        }
        let payload: Map<String, Value> =
            told.iter().map(|(field, _, value)| (field.name().to_owned(), value.as_str().into())).collect();
        let record = self.put_payload(&reference, &Value::Object(payload).to_string()).await?;
        let claims: Vec<NewClaim> = told
            .into_iter()
            .map(|(field, entity, value)| NewClaim { field, entity, value, source, share: Share::FULL })
            .collect();
        self.put_claims(Origin::Record(record), &claims).await
    }

    /// Whether the song goes by this title here, version words aside.
    async fn is_called(&mut self, song: i64, title: &str) -> Result<bool> {
        let names: Vec<String> = sqlx::query_scalar(
            "SELECT text FROM recording_alias WHERE recording_id = ?1 UNION SELECT title FROM track WHERE recording_id = ?1",
        )
        .bind(song)
        .fetch_all(self.conn())
        .await?;
        let (key, core) = (title_key(title), Title::parse(title).core_key());
        Ok(names.iter().any(|n| title_key(n) == key || Title::parse(n).core_key() == core))
    }

    /// Whether a service's year for `album` may be a claim about `release`: it is that album, and no date would be lost
    /// that nobody claims (one it was made with, or an edition's that was split off).
    async fn may_date(&mut self, release: i64, album: &str, year: i32) -> Result<bool> {
        let row: Option<(String, bool)> = sqlx::query_as(
            "SELECT a.text, r.date_year IS NULL OR (r.date_year = ?2 AND r.date_month IS NULL)
                    OR EXISTS (SELECT 1 FROM claim c WHERE c.release_id = r.id AND c.field = 'date' AND c.superseded_at IS NULL)
               FROM release r JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1 WHERE r.id = ?1",
        )
        .bind(release)
        .bind(year)
        .fetch_optional(self.conn())
        .await?;
        Ok(row.is_some_and(|(title, free)| free && album_key(&title) == album_key(album)))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::time::DurationMs;
    use chorus_metadata::consensus::consensus;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};
    use crate::{Materialised, NewStream, Store, TrackPlace};

    const DATE: FieldId = FieldId::Release(ReleaseField::Date);

    fn row(title: &str, year: Option<i32>) -> StreamSays {
        StreamSays {
            stream: "bandcamp:https://burial.bandcamp.com/track/archangel".parse().unwrap(),
            isrc: None,
            title: Some(title.into()),
            album: Some("Untrue".into()),
            year,
        }
    }

    /// The stream of Burial's "Archangel" on "Untrue", with what its row says.
    async fn found(store: &Store, says: &StreamSays) -> Materialised {
        let mut tx = store.write().await.unwrap();
        let new = NewStream {
            stream: says.stream.clone(),
            title: "Archangel".into(),
            artists: vec![artist("Burial")],
            album: says.album.clone(),
            year: None,
            duration: Some(DurationMs(200_000)),
            place: TrackPlace::default(),
            explicit: false,
        };
        let made = tx.materialise_stream(&new).await.unwrap();
        tx.keep_stream_says(says).await.unwrap();
        tx.commit().await.unwrap();
        made
    }

    async fn titles(store: &Store, song: i64) -> Vec<String> {
        let claims = store.claims(EntityKind::Recording, song).await.unwrap();
        let title = FieldId::Recording(RecordingField::Title);
        claims.into_iter().filter(|c| c.field == title && c.is_current()).map(|c| c.value).collect()
    }

    /// The year `release` shows, and how many claims there are about its date.
    async fn dated(store: &Store, release: i64) -> (Option<i64>, Option<i64>, usize) {
        let (year, month) = sqlx::query_as("SELECT date_year, date_month FROM release WHERE id = ?")
            .bind(release)
            .fetch_one(store.reader())
            .await
            .unwrap();
        let claims = store.claims(EntityKind::Release, release).await.unwrap();
        assert!(!consensus(DATE, &claims).disagreement, "a stream's year is no second opinion");
        (year, month, claims.iter().filter(|c| c.field == DATE && c.is_current()).count())
    }

    async fn release_of(store: &Store, made: Materialised) -> i64 {
        store.track(made.track).await.unwrap().unwrap().album_id.raw()
    }

    #[tokio::test]
    async fn a_title_in_another_language_is_kept_and_renames_nothing() {
        let (store, _dir) = store().await;
        let made = found(&store, &row("Archangel (2012 Remaster)", None)).await;
        let song = made.recording.raw();
        assert_eq!(titles(&store, song).await, [""; 0], "its own name says nothing new");
        found(&store, &row("大天使", None)).await;
        assert_eq!(titles(&store, song).await, ["大天使"]);
        found(&store, &row("Archangel", None)).await;
        assert_eq!(titles(&store, song).await, ["大天使"], "the service answers in one language or the other");
        assert_eq!(store.track(made.track).await.unwrap().unwrap().title, "Archangel");
    }

    #[tokio::test]
    async fn an_isrc_stays_when_a_later_row_leaves_it_out() {
        let (store, _dir) = store().await;
        let isrc = Isrc::parse("QZES71982312").ok();
        let song = found(&store, &StreamSays { isrc, ..row("Archangel", None) }).await.recording.raw();
        found(&store, &row("大天使", None)).await;
        assert_eq!(store.ids_told(song).await.unwrap(), ["QZES71982312"]);
        assert_eq!(titles(&store, song).await, ["大天使"]);
    }

    /// The year dates an album nobody else dates, until a file does.
    #[tokio::test]
    async fn a_streams_year_is_the_last_to_date_an_album() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/U/1.opus", "Archangel", 1, Codec::Opus);
        (f.tags.artists, f.tags.album_artists) = (vec![artist("Burial")], vec![artist("Burial")]);
        f.tags.edition.date = None;
        add_file(&store, &f).await;
        let release = release_of(&store, found(&store, &row("Archangel", Some(2012))).await).await;
        assert_eq!(dated(&store, release).await, (Some(2012), None, 1));
        f.tags.edition.date = PartialDate::parse("2007-11-05");
        add_file(&store, &f).await;
        assert_eq!(dated(&store, release).await, (Some(2007), Some(11), 2));
        found(&store, &row("Archangel", Some(2013))).await;
        assert_eq!(dated(&store, release).await, (Some(2007), Some(11), 2));
    }

    #[tokio::test]
    async fn a_year_of_another_album_or_beside_a_date_nobody_claims_is_left_out() {
        let (store, _dir) = store().await;
        let made = found(&store, &row("Archangel", None)).await;
        let release = release_of(&store, made).await;
        let other = StreamSays { album: Some("Street Halo".into()), ..row("Archangel", Some(2011)) };
        let mut tx = store.write().await.unwrap();
        tx.keep_stream_says(&other).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(dated(&store, release).await, (None, None, 0));
        sqlx::query("UPDATE release SET date_year = 2007, date_month = 11 WHERE id = ?")
            .bind(release)
            .execute(&store.writer)
            .await
            .unwrap();
        found(&store, &row("Archangel", Some(2007))).await;
        assert_eq!(dated(&store, release).await, (Some(2007), Some(11), 0));
    }
}
