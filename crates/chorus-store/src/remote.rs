//! Streams that became part of the library (docs/design/DISCOVERY.md §6): a search hit somebody
//! played, loved or put in a playlist gets rows, so it behaves like any other song.
//!
//! [`WriteTx::materialise_stream`] is idempotent (one copy per stream, the schema's
//! `copy_one_per_stream`) and uses the scan's own rules to decide what the stream is:
//! * **surely** a recording the library knows → another copy of it, on its track there;
//! * **maybe** one → a recording of its own, and a question for the owner (a review item);
//! * otherwise a new artist, release and recording, as the provider names them.
//!
//! A song that is only a stream is not owned: the library's lists leave it out.

use chorus_domain::asset::{CopyKind, Provenance};
use chorus_domain::audio::Codec;
use chorus_domain::change::{Change, Op};
use chorus_domain::credit::AliasSource;
use chorus_domain::entity::{Copy, Recording, Track};
use chorus_domain::id::Id;
use chorus_domain::identity::{AlbumSays, HeardOn, Placement, RecordingFacts, Verdict};
use chorus_domain::key::NameKey;
use chorus_domain::release::{PartialDate, PrimaryType};
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::DurationMs;
use chorus_domain::title::{Title, album_key, mentions_remaster};

use crate::library::{AlbumFrom, EditionFacts, TagArtist, TagFacts, public_id};
use crate::{Result, Store, StoreError, WriteTx};

/// A stream and what its provider says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStream {
    pub stream: StreamRef,
    pub title: String,
    /// At least one.
    pub artists: Vec<TagArtist>,
    pub album: Option<String>,
    pub year: Option<i32>,
    pub duration: Option<DurationMs>,
    pub place: TrackPlace,
}

/// Where an album's list has the song; unknown for a search's rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrackPlace {
    pub disc: Option<u32>,
    pub number: Option<u32>,
}

/// How a stream got its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// It was here already.
    Known,
    /// Now another copy of a recording the library had.
    Attached,
    /// A new recording.
    New,
}

/// Where a stream lives now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Materialised {
    pub recording: Id<Recording>,
    pub track: Id<Track>,
    pub copy: Id<Copy>,
    pub placed: Placed,
}

impl NewStream {
    /// The facts as tags say them, so the stream gets its release and recording by the same path
    /// as a file. Without an album, the song is its own single.
    fn facts(&self) -> TagFacts {
        TagFacts {
            title: self.title.clone(),
            artists: self.artists.clone(),
            album: self.album.clone().unwrap_or_else(|| self.title.clone()),
            album_artists: self
                .artists
                .iter()
                .take(1)
                .map(|a| TagArtist { join: String::new(), ..a.clone() })
                .collect(),
            disc: self.place.disc,
            track: self.place.number,
            edition: EditionFacts {
                date: self.year.and_then(PartialDate::year_only),
                primary_type: self.album.is_none().then_some(PrimaryType::Single),
                album_from: AlbumFrom::Provider,
                ..EditionFacts::default()
            },
            recording_mbid: None,
            release_mbid: None,
            isrcs: Vec::new(),
            composers: Vec::new(),
            genres: Vec::new(),
        }
    }
}

impl WriteTx {
    /// Give a stream its place in the library (see the module docs).
    pub async fn materialise_stream(&mut self, s: &NewStream) -> Result<Materialised> {
        if s.artists.is_empty() {
            return Err(StoreError::Uncredited(s.stream.to_string()));
        }
        if let Some(known) = self.stream_copy(&s.stream).await? {
            self.number_track(s, known.track).await?;
            return Ok(known);
        }
        let facts = s.facts();
        let artists = self.resolve_artists(&facts.artists, AliasSource::Provider).await?;
        let judged = self.judge_stream(s, artists.iter().map(|a| a.raw()).collect()).await?;
        let same = judged
            .iter()
            .filter_map(|j| match j.verdict {
                Verdict::Merge { confidence } => Some((confidence, j.id)),
                Verdict::Review { .. } | Verdict::Distinct => None,
            })
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        let (recording, placed) = if let Some((_, id)) = same {
            (Id::from_raw(id), Placed::Attached)
        } else {
            let credit = self.credit_for(&facts.artists, &artists).await?;
            (self.resolve_recording(&facts, credit, s.duration).await?, Placed::New)
        };
        let track = if let Some(track) = self.track_of(recording).await? {
            self.number_track(s, Id::from_raw(track)).await?;
            track
        } else {
            let release = self.resolve_release(&facts, None).await?;
            let credit = self.credit_for(&facts.artists, &artists).await?;
            self.place_track(&facts, s.duration, release, recording, credit).await?
        };
        if placed == Placed::New {
            let uuid = self.recording_uuid(recording).await?;
            for j in &judged {
                if let Verdict::Review { confidence } = j.verdict {
                    self.open_review("merge_recordings", [&j.uuid, &uuid], &j.evidence, confidence).await?;
                }
            }
        }
        let copy = self.insert_stream_copy(s, recording, track).await?;
        self.record(Change::Assets { recording });
        Ok(Materialised { recording, track: Id::from_raw(track), copy, placed })
    }

    /// A song heard before its album's list was known has no number; give it the list's.
    async fn number_track(&mut self, s: &NewStream, track: Id<Track>) -> Result<()> {
        let (Some(album), Some(number)) = (&s.album, s.place.number) else { return Ok(()) };
        let (release, title) = self.release_of_track(track).await?;
        if NameKey::text(&title) != NameKey::text(album) {
            return Ok(());
        }
        let (track, position, printed) = (track.raw(), i64::from(number), number.to_string());
        let disc = i64::from(s.place.disc.unwrap_or(1));
        let done = sqlx::query!(
            "UPDATE track SET position = ?, number = ? WHERE id = ? AND position IS NULL
               AND medium_id IN (SELECT id FROM medium WHERE position = ?)",
            position,
            printed,
            track,
            disc
        )
        .execute(self.conn())
        .await?;
        if done.rows_affected() > 0 {
            self.record(Change::Release { id: release, op: Op::Upsert });
        }
        Ok(())
    }

    /// Recordings of the same artists with the same title that may be this stream.
    async fn judge_stream(
        &mut self,
        s: &NewStream,
        mut artists: Vec<i64>,
    ) -> Result<Vec<crate::identify::JudgedRecording>> {
        artists.sort_unstable();
        artists.dedup();
        let Some(first) = artists.first().copied() else { return Ok(Vec::new()) };
        let title = Title::parse(&s.title);
        let core = title.core_key();
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", a.text AS "title!: String" FROM recording r
               JOIN recording_alias a ON a.recording_id = r.id AND a.is_primary = 1
               WHERE r.credit_id IN (SELECT credit_id FROM artist_credit_part WHERE artist_id = ?)"#,
            first
        )
        .fetch_all(self.conn())
        .await?;
        let near: Vec<i64> =
            rows.into_iter().filter(|r| Title::parse(&r.title).core_key() == core).map(|r| r.id).collect();
        let releases = self.releases_titled(&near, s.album.as_deref()).await?;
        let says = s.album.iter().map(|a| AlbumSays { title: a.clone(), ..AlbumSays::default() }).collect::<Vec<_>>();
        let facts = RecordingFacts {
            mbids: Vec::new(),
            isrcs: Vec::new(),
            artists,
            remastered: [Some(s.title.as_str()), s.album.as_deref()].into_iter().flatten().any(mentions_remaster),
            title,
            duration_ms: s.duration.map(|d| d.0),
            releases,
            heard_on: HeardOn::of(&says),
            // Without an album it is filed as a single named after it.
            albums: vec![album_key(s.album.as_deref().unwrap_or(&s.title))],
        };
        self.judge_against(&near, &facts).await
    }

    /// The releases of these recordings that are the album the provider names, so a stream of an
    /// album's song is judged as that song. The provider's track number is no place there: another
    /// edition may number its songs otherwise.
    async fn releases_titled(&mut self, recordings: &[i64], album: Option<&str>) -> Result<Vec<Placement>> {
        let Some(album) = album.map(Title::parse) else { return Ok(Vec::new()) };
        let list = crate::browse::id_list(recordings)?;
        let rows = sqlx::query!(
            r#"SELECT DISTINCT t.release_id AS "release!: i64", a.text AS "title!: String" FROM track t
               JOIN release_alias a ON a.release_id = t.release_id AND a.is_primary = 1
               WHERE t.recording_id IN (SELECT value FROM json_each(?))"#,
            list
        )
        .fetch_all(self.conn())
        .await?;
        let named = |t: &str| {
            let t = Title::parse(t);
            t.core_key() == album.core_key() && t.version() == album.version()
        };
        Ok(rows.into_iter().filter(|r| named(&r.title)).map(|r| Placement { release: r.release, at: None }).collect())
    }

    /// The track a recording is heard on here: one that can play first, then a visible album's.
    async fn track_of(&mut self, recording: Id<Recording>) -> Result<Option<i64>> {
        let raw = recording.raw();
        Ok(sqlx::query_scalar!(
            r#"SELECT t.id AS "id!: i64" FROM track t JOIN release r ON r.id = t.release_id
               WHERE t.recording_id = ?
               ORDER BY EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.playable = 1) DESC, r.hidden, r.owned DESC, t.id LIMIT 1"#,
            raw
        )
        .fetch_optional(self.conn())
        .await?)
    }

    async fn recording_uuid(&mut self, recording: Id<Recording>) -> Result<String> {
        let raw = recording.raw();
        Ok(sqlx::query_scalar!("SELECT uuid FROM recording WHERE id = ?", raw).fetch_one(self.conn()).await?)
    }

    async fn stream_copy(&mut self, stream: &StreamRef) -> Result<Option<Materialised>> {
        stream_copy(self.conn(), stream).await
    }

    /// The copy itself, and the provider's id as evidence on the recording.
    async fn insert_stream_copy(&mut self, s: &NewStream, recording: Id<Recording>, track: i64) -> Result<Id<Copy>> {
        let provider = s.stream.provider();
        let (uuid, rec, kind) = (public_id(), recording.raw(), CopyKind::Remote.as_str());
        let (name, key, codec) = (provider.as_str(), s.stream.key(), provider.usual_codec().as_str());
        // The codec is the provider's usual one, a guess until the stream first plays (codec_known).
        let provenance = Provenance::Stream.as_str();
        let duration = s.duration.and_then(|d| i64::try_from(d.0).ok());
        let now = self.now().0;
        let id = sqlx::query_scalar!(
            r#"INSERT INTO copy (uuid, recording_id, track_id, kind, provider, provider_ref, provenance, codec, codec_known, duration_ms, added_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            rec,
            track,
            kind,
            name,
            key,
            provenance,
            codec,
            duration,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let namespace = namespace_of(provider);
        sqlx::query!(
            "INSERT OR IGNORE INTO external_id (namespace, value, source, recording_id) VALUES (?, ?, 'provider', ?)",
            namespace,
            key,
            rec
        )
        .execute(self.conn())
        .await?;
        Ok(Id::from_raw(id))
    }
}

/// `external_id.namespace` of a provider's track ids.
const fn namespace_of(p: ProviderId) -> &'static str {
    match p {
        ProviderId::YtMusic => "ytmusic",
        ProviderId::YouTube => "youtube_video",
        ProviderId::SoundCloud => "soundcloud",
        ProviderId::Bandcamp => "bandcamp",
    }
}

async fn stream_copy(conn: &mut sqlx::SqliteConnection, stream: &StreamRef) -> Result<Option<Materialised>> {
    let (provider, key) = (stream.provider().as_str(), stream.key());
    let row = sqlx::query!(
        r#"SELECT id AS "id!: i64", recording_id AS "recording!: i64", track_id AS "track!: i64" FROM copy
           WHERE provider = ? AND provider_ref = ? AND ifnull(segment_start_ms, -1) = -1 AND file_id IS NULL
             AND track_id IS NOT NULL"#,
        provider,
        key
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| Materialised {
        recording: Id::from_raw(r.recording),
        track: Id::from_raw(r.track),
        copy: Id::from_raw(r.id),
        placed: Placed::Known,
    }))
}

impl Store {
    /// What a provider really sends for a stream, learnt when it plays: until then its copies show
    /// the provider's usual codec and `codec_known` is 0. Writes (and tells the clients) only when
    /// the codec, the bitrate or that fact changes.
    pub async fn note_stream_quality(&self, stream: &StreamRef, codec: Codec, kbps: Option<u32>) -> Result<()> {
        let (provider, key, codec, kbps) =
            (stream.provider().as_str(), stream.key(), codec.as_str(), kbps.map(i64::from));
        let known = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM copy WHERE provider = ?1 AND provider_ref = ?2 AND kind = 'remote'
                 AND (codec_known = 0 OR codec <> ?3 OR (?4 IS NOT NULL AND bitrate_kbps IS NOT ?4))) AS "stale!: bool""#,
            provider,
            key,
            codec,
            kbps
        )
        .fetch_one(self.reader())
        .await?;
        if !known {
            return Ok(());
        }
        let mut tx = self.write().await?;
        let recordings = sqlx::query_scalar!(
            r#"UPDATE copy SET codec = ?3, codec_known = 1, bitrate_kbps = ifnull(?4, bitrate_kbps)
               WHERE provider = ?1 AND provider_ref = ?2 AND kind = 'remote' RETURNING recording_id AS "id!: i64""#,
            provider,
            key,
            codec,
            kbps
        )
        .fetch_all(tx.conn())
        .await?;
        for r in recordings {
            tx.record(Change::Assets { recording: Id::from_raw(r) });
        }
        tx.commit().await?;
        Ok(())
    }

    /// The streams of songs somebody loves, has in a playlist or on a loved album: the server keeps
    /// what it has of them.
    pub async fn streams_to_keep(&self) -> Result<Vec<StreamRef>> {
        let rows = sqlx::query!(
            r#"SELECT DISTINCT c.provider AS "provider!: String", c.provider_ref AS "key!: String" FROM copy c
               WHERE c.kind = 'remote' AND c.status = 'present' AND c.provider IS NOT NULL AND c.provider_ref IS NOT NULL
                 AND (c.recording_id IN (SELECT recording_id FROM liked WHERE feeling = 'love')
                      OR c.recording_id IN (SELECT recording_id FROM playlist_entry)
                      OR c.recording_id IN (SELECT recording_id FROM download WHERE state = 'waiting')
                      OR c.track_id IN (SELECT t.id FROM star s JOIN release r ON r.release_group_id = s.release_group_id
                                        JOIN track t ON t.release_id = r.id))"#
        )
        .fetch_all(self.reader())
        .await?;
        let stream = |p: &str, key: &str| StreamRef::parse(ProviderId::parse(p)?, key).ok();
        Ok(rows.iter().filter_map(|r| stream(&r.provider, &r.key)).collect())
    }

    /// The recording a stream is a copy of, when it was materialised (playlist files name streams).
    pub async fn recording_of_stream(&self, stream: &StreamRef) -> Result<Option<Id<Recording>>> {
        let mut conn = self.reader().acquire().await?;
        Ok(stream_copy(&mut conn, stream).await?.map(|m| m.recording))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::copy_rule::Network;
    use chorus_domain::like::Feeling;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};
    use crate::{PlaySource, RowSource};

    fn hit(id: &str, who: &str, title: &str, ms: u64) -> NewStream {
        NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, id).unwrap(),
            title: title.into(),
            artists: vec![artist(who)],
            album: Some("Untrue".into()),
            year: Some(2007),
            duration: Some(DurationMs(ms)),
            place: TrackPlace::default(),
        }
    }

    async fn take(store: &Store, s: &NewStream) -> Materialised {
        let mut tx = store.write().await.unwrap();
        let m = tx.materialise_stream(s).await.unwrap();
        tx.commit().await.unwrap();
        m
    }

    async fn shown(store: &Store) -> (u64, u64) {
        let c = store.counts().await.unwrap();
        (c.recordings, c.artists)
    }

    #[tokio::test]
    async fn a_stream_of_an_owned_song_is_another_copy_and_the_file_still_plays() {
        let (store, _dir) = store().await;
        let (rec, track) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        let s = hit("4IJI6soiQhI", "burial", "Archangel", 201_000);
        let m = take(&store, &s).await;
        assert_eq!((m.recording, m.track, m.placed), (rec, track, Placed::Attached));
        assert_eq!(take(&store, &s).await, Materialised { placed: Placed::Known, ..m }, "idempotent");
        assert_eq!(store.recording_of_stream(&s.stream).await.unwrap(), Some(rec));
        let best = store.best_source(track, None, Network::Any).await.unwrap().unwrap();
        assert!(matches!(best, PlaySource::File(_)), "Opus streams never beat an owned file by themselves");
        let PlaySource::Stream(got) = store.copy_source(m.copy).await.unwrap().unwrap() else { panic!("a stream") };
        assert_eq!(got.stream, s.stream);
        let copies = store.recording_copies(rec, chorus_domain::catalog::HiddenRows::Exclude, None).await.unwrap();
        assert!(copies.iter().all(|c| c.streamable) && copies.len() == 2);
    }

    #[tokio::test]
    async fn a_stream_without_an_album_never_joins_the_album_named_like_it() {
        let (store, _dir) = store().await;
        let (_, track) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        let owned = store.track(track).await.unwrap().unwrap().album_id;
        let upload = NewStream { album: None, ..hit("4IJI6soiQhI", "Burial", "Untrue", 169_000) };
        let m = take(&store, &upload).await;
        assert_ne!(store.track(m.track).await.unwrap().unwrap().album_id, owned);
        assert_eq!(store.album_tracks(owned).await.unwrap().len(), 1);
        // The album's own song of that name, from a row that says so, does.
        let named = take(&store, &hit("tIOBLlehkpA", "Burial", "Untrue", 376_000)).await;
        assert_eq!(store.track(named.track).await.unwrap().unwrap().album_id, owned);
    }

    #[tokio::test]
    async fn a_streamed_albums_songs_stand_in_its_order_even_one_heard_before() {
        let (store, _dir) = store().await;
        let place = |number| TrackPlace { disc: Some(1), number: Some(number) };
        let (archangel, raver) =
            (hit("4IJI6soiQhI", "Burial", "Archangel", 1), hit("tIOBLlehkpA", "Burial", "Raver", 2));
        let m = take(&store, &archangel).await;
        take(&store, &NewStream { place: place(1), ..raver }).await;
        take(&store, &NewStream { place: place(2), ..archangel }).await;
        let album = store.track(m.track).await.unwrap().unwrap().album_id;
        let rows = store.album_tracks(album).await.unwrap();
        let rows: Vec<_> = rows.iter().map(|t| (t.title.as_str(), t.number)).collect();
        assert_eq!(rows, [("Raver", Some(1)), ("Archangel", Some(2))]);
    }

    #[tokio::test]
    async fn a_stream_stays_out_of_the_lists_whoever_loves_it() {
        let (store, _dir) = store().await;
        add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let before = shown(&store).await;
        let m = take(&store, &hit("4IJI6soiQhI", "Four Tet", "Moth", 300_000)).await;
        assert_eq!(m.placed, Placed::New);
        assert_eq!(shown(&store).await, before, "played once: not in the library");
        let row = store.track(m.track).await.unwrap().expect("a queue can still show and play it");
        assert_eq!((row.title.as_str(), row.source), ("Moth", RowSource::Stream(ProviderId::YtMusic)));
        assert_eq!(row.artist, "Four Tet");
        // In every other way a song like the rest: its pages open, and the sources are asked.
        let album = store.album(row.album_id).await.unwrap().expect("its album's page");
        assert_eq!((album.song_count, store.album_tracks(row.album_id).await.unwrap().len()), (1, 1));
        let page = store.recording_detail(m.recording, chorus_domain::catalog::HiddenRows::Exclude).await.unwrap();
        assert!(!page.expect("its own page").owned);
        let words = chorus_domain::lyrics::LyricsSource::Lrclib;
        assert!(
            store.lyrics_candidates(words, chorus_domain::time::UnixMs(0), 10).await.unwrap().contains(&m.recording)
        );

        // Loved, it is among the loved songs (owner, 2026-12-13), and still in no library list.
        let mut tx = store.write().await.unwrap();
        let key = crate::LikeKey { recording: Some(m.recording), text: None, recording_mbid: None };
        tx.set_like(user, &key, Some(Feeling::Love)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(shown(&store).await, before);
        assert_eq!(store.tracks_page(10, 0).await.unwrap().len(), 1);
        assert_eq!(store.artists().await.unwrap().len(), 1);

        // Its file arrives: now it is the library's.
        let mut f = file("a/moth.flac", "Moth", 1, Codec::Flac);
        f.tags.artists = vec![crate::testutil::artist("Four Tet")];
        f.tags.album_artists = f.tags.artists.clone();
        add_file(&store, &f).await;
        assert_eq!(shown(&store).await, (before.0 + 1, before.1 + 1));
    }

    #[tokio::test]
    async fn a_doubtful_match_is_its_own_song_with_a_question() {
        let (store, _dir) = store().await;
        let (rec, _) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        let elsewhere = NewStream { album: Some("Tunes".into()), ..hit("4IJI6soiQhI", "Burial", "Archangel", 204_000) };
        let m = take(&store, &elsewhere).await;
        assert!(m.placed == Placed::New && m.recording != rec);
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM review_item WHERE kind = 'merge_recordings'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(n, 1);
        let same = take(&store, &hit("bIOBLlehkpA", "Burial", "Archangel", 204_000)).await;
        assert_eq!((same.placed, same.recording), (Placed::Attached, rec), "named as its album's, it is that song");
        // Another version is another song, and nobody is asked.
        let live = take(&store, &hit("tIOBLlehkpA", "Burial", "Archangel (Live)", 200_000)).await;
        assert!(live.placed == Placed::New && live.recording != m.recording);
    }
}
