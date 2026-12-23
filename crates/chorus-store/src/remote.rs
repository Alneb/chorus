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
use chorus_domain::entity::{Copy, Recording, Release, Track};
use chorus_domain::id::Id;
use chorus_domain::identity::{AlbumSays, HeardOn, Placement, RecordingFacts, Verdict};
use chorus_domain::key::NameKey;
use chorus_domain::matching::title_key;
use chorus_domain::release::{PartialDate, PrimaryType};
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::DurationMs;
use chorus_domain::title::{Title, album_key, mentions_remaster};
use chorus_domain::upload;

use crate::library::{AlbumFrom, EditionFacts, TagArtist, TagFacts, public_id};
use crate::merge::{Actor, Decision, MergeKind};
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

/// A song that is one stream, and a text it was found for ([`Store::found_streams`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundStream {
    pub stream: StreamRef,
    pub title: String,
    pub artist: String,
    pub duration: Option<DurationMs>,
    pub wanted_title: String,
    pub wanted_artist: String,
    /// The rows a guess was chosen from ([`crate::KeptGuess::others`]).
    pub others: Option<String>,
}

/// A song that stands alone ([`Store::lone_streams`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoneStream {
    pub stream: StreamRef,
    pub recording: Id<Recording>,
    pub title: String,
    pub duration_ms: Option<u64>,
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
        self.materialise_listed(s, &[]).await
    }

    /// As [`Self::materialise_stream`], for a stream of an album whose songs are `listed`, by title. They
    /// tell an album of ours from another one of the same artist and name.
    pub async fn materialise_listed(&mut self, s: &NewStream, listed: &[&str]) -> Result<Materialised> {
        if s.artists.is_empty() {
            return Err(StoreError::Uncredited(s.stream.to_string()));
        }
        if let Some(known) = self.stream_copy(&s.stream).await? {
            let track = self.onto_listed(s, known.track, false, listed).await?;
            self.number_stream(s, track).await?;
            return Ok(Materialised { track, ..known });
        }
        let (recording, track, placed) = self.place_stream(s, None, listed).await?;
        let copy = self.insert_stream_copy(s, recording, track).await?;
        self.record(Change::Assets { recording });
        self.number_stream(s, Id::from_raw(track)).await?;
        Ok(Materialised { recording, track: Id::from_raw(track), copy, placed })
    }

    /// The recording and the track a stream belongs on, made when there is none. `but`: not this
    /// recording (the one the stream is taken from).
    async fn place_stream(
        &mut self,
        s: &NewStream,
        but: Option<Id<Recording>>,
        listed: &[&str],
    ) -> Result<(Id<Recording>, i64, Placed)> {
        // An upload's text is read by the songs its artist is known to have, whatever its language.
        let read = match (&s.album, s.artists.first()) {
            (None, Some(a)) => {
                let known = songs_of(self.conn(), &a.name).await?;
                read_as_known(&s.title, &known)
            }
            _ => None,
        };
        let written = &s.title;
        let s = &NewStream { title: read.unwrap_or_else(|| written.clone()), ..s.clone() };
        let facts = s.facts();
        let artists = self.resolve_artists(&facts.artists, AliasSource::Provider).await?;
        let judged = self.judge_stream(s, artists.iter().map(|a| a.raw()).collect(), but).await?;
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
            let track = self.onto_listed(s, Id::from_raw(track), true, listed).await?;
            self.number_track(s, track).await?;
            track.raw()
        } else {
            let mut facts = facts;
            let mut release = self.release_of_stream(s, &facts, listed).await?;
            // The album has this song already, recorded or cut another way (a video, a single's cut):
            // this one is its version, on a single of its own, and no second song of the album.
            if s.album.is_some()
                && let Some(artist) = artists.first()
                && let Some(song) = self.has_song_titled(release, &facts.title, artist.raw(), recording).await?
            {
                facts = NewStream { album: None, place: TrackPlace::default(), ..s.clone() }.facts();
                release = self.resolve_release(&facts, None).await?;
                self.relate_other(recording, song).await?;
            }
            let credit = self.credit_for(&facts.artists, &artists).await?;
            self.place_track(&facts, s.duration, release, recording, credit).await?
        };
        if *written != s.title {
            // What the uploader wrote stays: a search finds it, and a later reading can start from it.
            let (id, key) = (recording.raw(), title_key(written));
            sqlx::query!(
                "INSERT OR IGNORE INTO recording_alias (recording_id, text, source, is_primary, title_key) VALUES (?, ?, 'provider', 0, ?)",
                id,
                written,
                key
            )
            .execute(self.conn())
            .await?;
        }
        if placed == Placed::New {
            if let Some(artist) = artists.first() {
                self.relate_recording(recording, artist.raw()).await?;
            }
            let uuid = self.recording_uuid(recording).await?;
            for j in &judged {
                if let Verdict::Review { confidence } = j.verdict {
                    self.open_review("merge_recordings", [&j.uuid, &uuid], &j.evidence, confidence).await?;
                }
            }
        }
        Ok((recording, track, placed))
    }

    /// Give a stream whose names were read wrongly, or that stands on an album it isn't of, its place
    /// again, under `s`'s names. What people
    /// did with the old song (listens, likes, playlists) follows it. `None`: it stayed where it was.
    /// [`WriteTx::settle_library`] then clears what is left empty.
    pub async fn replace_stream(&mut self, s: &NewStream) -> Result<Option<Id<Recording>>> {
        let Some(was) = self.stream_copy(&s.stream).await? else { return Ok(None) };
        let (recording, track, placed) = self.place_stream(s, Some(was.recording), &[]).await?;
        if recording == was.recording {
            return Ok(None);
        }
        let (copy, rec) = (was.copy.raw(), recording.raw());
        sqlx::query!("UPDATE copy SET recording_id = ?, track_id = ? WHERE id = ?", rec, track, copy)
            .execute(self.conn())
            .await?;
        let (old_release, _) = self.release_of_track(was.track).await?;
        let (release, _) = self.release_of_track(Id::from_raw(track)).await?;
        let why = by_itself();
        self.merge(MergeKind::Recording, was.recording.raw(), rec, &why).await?;
        // Its own single comes along, with its picture.
        if placed == Placed::New && old_release != release && self.only_holds(old_release, recording).await? {
            self.merge(MergeKind::Release, old_release.raw(), release.raw(), &why).await?;
        }
        self.record(Change::Assets { recording });
        Ok(Some(recording))
    }

    /// Whether `release` has no track of another recording.
    async fn only_holds(&mut self, release: Id<Release>, recording: Id<Recording>) -> Result<bool> {
        let (release, recording) = (release.raw(), recording.raw());
        Ok(!sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM track WHERE release_id = ? AND recording_id <> ?) AS "other!: bool""#,
            release,
            recording
        )
        .fetch_one(self.conn())
        .await?)
    }

    /// One recording may be out as a single and on an album (owner, 2026-12-16): the album's track is
    /// the one it usually plays as, the single's the one for who opens the single. So a stream goes
    /// where its list has it, when that is the album and its song stood alone, or (a stream not here
    /// yet) the single of an album's song. Returns its track; a track left without a copy is gone.
    async fn onto_listed(
        &mut self,
        s: &NewStream,
        track: Id<Track>,
        is_new: bool,
        songs: &[&str],
    ) -> Result<Id<Track>> {
        let Some(listed) = &s.album else { return Ok(track) };
        let raw = track.raw();
        let t = sqlx::query!(
            r#"SELECT t.title, t.credit_id AS "credit!: i64", t.recording_id AS "recording!: i64", r.owned AS "owned!: bool"
               FROM track t JOIN release r ON r.id = t.release_id WHERE t.id = ?"#,
            raw
        )
        .fetch_one(self.conn())
        .await?;
        let (stands_on, name) = self.release_of_track(track).await?;
        let alone = |album: &str| NameKey::text(album) == NameKey::text(&t.title);
        let wanted =
            if alone(&name) { !t.owned && !alone(listed) } else { is_new && s.place.number.is_some() && alone(listed) };
        if !wanted {
            return Ok(track);
        }
        let facts = TagFacts { title: t.title.clone(), ..s.facts() };
        let release = self.release_of_stream(s, &facts, songs).await?;
        if release == stands_on {
            return Ok(track);
        }
        let artist: Option<i64> =
            sqlx::query_scalar("SELECT artist_id FROM artist_credit_part WHERE credit_id = ? AND position = 0")
                .bind(t.credit)
                .fetch_optional(self.conn())
                .await?;
        // The album has another recording of it in that place.
        if let Some(artist) = artist
            && let Some(song) = self.has_song_titled(release, &t.title, artist, Id::from_raw(t.recording)).await?
        {
            self.relate_other(Id::from_raw(t.recording), song).await?;
            return Ok(track);
        }
        let there = self.place_track(&facts, s.duration, release, Id::from_raw(t.recording), t.credit).await?;
        // YouTube and YouTube Music know one video by one id.
        let key = s.stream.key();
        sqlx::query!("UPDATE copy SET track_id = ? WHERE track_id = ? AND provider_ref = ?", there, raw, key)
            .execute(self.conn())
            .await?;
        let kept =
            sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM copy WHERE track_id = ?) AS "kept!: bool""#, raw)
                .fetch_one(self.conn())
                .await?;
        if !kept {
            self.merge(MergeKind::Track, raw, there, &by_itself()).await?;
        }
        self.record(Change::Release { id: stands_on, op: Op::Upsert });
        self.record(Change::Assets { recording: Id::from_raw(t.recording) });
        Ok(Id::from_raw(there))
    }

    /// The number of a stream's song: the one its row came with, else the one the album's kept list says.
    async fn number_stream(&mut self, s: &NewStream, track: Id<Track>) -> Result<()> {
        self.number_track(s, track).await?;
        if s.album.is_some() {
            let (release, _) = self.release_of_track(track).await?;
            self.number_from_list(release).await?;
        }
        Ok(())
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
            "UPDATE track SET position = ?, number = ? WHERE id = ? AND position IS NULL AND number IS NULL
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
        but: Option<Id<Recording>>,
    ) -> Result<Vec<crate::identify::JudgedRecording>> {
        artists.sort_unstable();
        artists.dedup();
        let Some(first) = artists.first().copied() else { return Ok(Vec::new()) };
        let title = Title::parse(&s.title);
        let core = title.core_key();
        let rows = crate::versions::titles_of(self.conn(), first).await?;
        let near: Vec<i64> = rows
            .into_iter()
            .filter(|(id, title)| but.is_none_or(|b| b.raw() != *id) && Title::parse(title).core_key() == core)
            .map(|(id, _)| id)
            .collect();
        let releases = self.releases_titled(&near, s.album.as_deref()).await?;
        let says = s.album.iter().map(|a| AlbumSays { title: a.clone(), ..AlbumSays::default() }).collect::<Vec<_>>();
        let facts = RecordingFacts {
            linked: Vec::new(),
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
               ORDER BY EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.playable = 1) DESC, r.hidden, r.owned DESC,
                 EXISTS (SELECT 1 FROM release_alias n WHERE n.release_id = r.id AND n.is_primary = 1 AND lower(n.text) = lower(t.title)),
                 t.id LIMIT 1"#,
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

/// A merge chorus makes to put its own filing right.
const fn by_itself() -> Decision {
    Decision { actor: Actor::Auto, evidence: Vec::new(), confidence: None, scorer: None, features: None }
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

/// The songs an artist is known to have, by their titles without decorations.
async fn songs_of(conn: &mut sqlx::SqliteConnection, artist: &str) -> Result<Vec<String>> {
    let key = NameKey::artist(artist);
    let key = key.as_str();
    let titles = sqlx::query_scalar!(
        r#"SELECT DISTINCT a.text AS "title!: String" FROM artist_alias n
           JOIN artist_credit_part p ON p.artist_id = n.artist_id JOIN recording r ON r.credit_id = p.credit_id
           JOIN recording_alias a ON a.recording_id = r.id AND a.is_primary = 1 WHERE n.key = ?"#,
        key
    )
    .fetch_all(conn)
    .await?;
    let mut songs: Vec<String> = titles.iter().map(|t| Title::parse(t).core().to_owned()).collect();
    songs.sort_unstable();
    songs.dedup();
    Ok(songs)
}

/// [`upload::read`], where it says something else than the text.
pub fn read_as_known(text: &str, songs: &[String]) -> Option<String> {
    let songs: Vec<&str> = songs.iter().map(String::as_str).collect();
    upload::read(text, &songs).map(|r| r.title).filter(|t| t != text)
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

/// An upload as its row says it, with its one artist and no album; `None` when its address can't be read.
fn upload(provider: &str, key: &str, title: String, artist: String, duration_ms: Option<i64>) -> Option<NewStream> {
    Some(NewStream {
        stream: StreamRef::parse(ProviderId::parse(provider)?, key).ok()?,
        title,
        artists: vec![TagArtist { name: artist, join: String::new(), mbid: None }],
        album: None,
        year: None,
        duration: duration_ms.and_then(|d| u64::try_from(d).ok()).map(DurationMs),
        place: TrackPlace::default(),
    })
}

impl Store {
    /// What a provider really sends for a stream, learnt when it plays: until then its copies show
    /// the provider's usual codec and `codec_known` is 0. Writes (and tells the clients) only when
    /// the codec, the bitrate or that fact changes.
    pub async fn note_stream_quality(&self, stream: &StreamRef, codec: Codec, kbps: Option<u32>) -> Result<()> {
        let (provider, key, codec, kbps) =
            (stream.provider().as_str(), stream.key(), codec.as_str(), kbps.map(i64::from));
        let known = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM copy WHERE provider = ?1 AND provider_ref = ?2 AND file_id IS NULL AND kind = 'remote'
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
               WHERE provider = ?1 AND provider_ref = ?2 AND file_id IS NULL AND kind = 'remote' RETURNING recording_id AS "id!: i64""#,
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
                 AND (c.recording_id IN (SELECT recording_id FROM liked WHERE feeling = 'love' AND user_id NOT IN (SELECT id FROM user WHERE guest = 1))
                      OR c.recording_id IN (SELECT e.recording_id FROM playlist_entry e JOIN playlist p ON p.id = e.playlist_id
                                            JOIN user u ON u.id = p.owner_id WHERE u.guest = 0 AND e.recording_id IS NOT NULL)
                      OR c.recording_id IN (SELECT recording_id FROM download WHERE state = 'waiting')
                      OR c.track_id IN (SELECT t.id FROM star s JOIN user u ON u.id = s.user_id AND u.guest = 0
                                        JOIN release r ON r.release_group_id = s.release_group_id
                                        JOIN track t ON t.release_id = r.id))"#
        )
        .fetch_all(self.reader())
        .await?;
        let stream = |p: &str, key: &str| StreamRef::parse(ProviderId::parse(p)?, key).ok();
        Ok(rows.iter().filter_map(|r| stream(&r.provider, &r.key)).collect())
    }

    /// Songs that are one stream and nothing else, found for a text somebody listened to or put in a
    /// playlist: one row per text, the most listened first. Their names were read from an upload, so
    /// the text tells whether rightly. Left out: what a person edited and what MusicBrainz knows.
    pub async fn found_streams(&self) -> Result<Vec<FoundStream>> {
        let rows = sqlx::query!(
            r#"WITH wish AS (
                 SELECT g.recording_id, l.title, l.artist, g.others, COUNT(*) AS n
                 FROM text_guess g JOIN listen l ON l.user_id = g.user_id AND l.messy_key = g.messy_key
                 GROUP BY g.user_id, g.messy_key
                 UNION ALL
                 SELECT k.recording_id, l.title, l.artist, NULL, COUNT(*)
                 FROM listen_link k JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
                 GROUP BY k.user_id, k.messy_key
                 UNION ALL
                 SELECT g.recording_id, json_extract(e.hints, '$.title'), json_extract(e.hints, '$.artist'), g.others, 0
                 FROM entry_guess g JOIN playlist_entry e ON e.id = g.entry_id
                 UNION ALL
                 SELECT e.recording_id, json_extract(e.hints, '$.title'), json_extract(e.hints, '$.artist'), NULL, 0
                 FROM playlist_entry e WHERE e.recording_id IS NOT NULL)
               SELECT c.provider AS "provider!: String", c.provider_ref AS "key!: String",
                      a.text AS "title!: String", p.credited_as AS "artist!: String", r.duration_ms,
                      w.title AS "wanted_title!: String", w.artist AS "wanted_artist!: String", w.others AS "others?: String"
               FROM wish w JOIN recording r ON r.id = w.recording_id
               JOIN copy c ON c.recording_id = r.id
               JOIN recording_alias a ON a.recording_id = r.id AND a.is_primary = 1
               JOIN artist_credit_part p ON p.credit_id = r.credit_id
               WHERE r.mbid IS NULL AND r.owned = 0 AND c.kind = 'remote' AND c.provider <> 'bandcamp'
                 AND w.title IS NOT NULL AND w.artist IS NOT NULL
                 AND (SELECT COUNT(*) FROM copy o WHERE o.recording_id = r.id) = 1
                 AND (SELECT COUNT(*) FROM artist_credit_part o WHERE o.credit_id = r.credit_id) = 1
                 AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'recording' AND o.id = r.id)
               ORDER BY w.n DESC, c.id, w.title, w.artist"#
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                Some(FoundStream {
                    stream: StreamRef::parse(ProviderId::parse(&r.provider)?, &r.key).ok()?,
                    title: r.title,
                    artist: r.artist,
                    duration: r.duration_ms.and_then(|d| u64::try_from(d).ok()).map(DurationMs),
                    wanted_title: r.wanted_title,
                    wanted_artist: r.wanted_artist,
                    others: r.others,
                })
            })
            .collect())
    }

    /// Songs that are one upload and nothing else, as they are called now. Left out: what a person
    /// edited, what MusicBrainz knows, and what stands on an owned album.
    pub async fn lone_uploads(&self) -> Result<Vec<NewStream>> {
        let rows = sqlx::query!(
            r#"SELECT c.provider AS "provider!: String", c.provider_ref AS "key!: String",
                      a.text AS "title!: String", p.credited_as AS "artist!: String", r.duration_ms
               FROM recording r JOIN copy c ON c.recording_id = r.id
               JOIN recording_alias a ON a.recording_id = r.id AND a.is_primary = 1
               JOIN artist_credit_part p ON p.credit_id = r.credit_id
               WHERE r.mbid IS NULL AND r.owned = 0 AND c.kind = 'remote' AND c.provider IN ('youtube', 'ytmusic', 'soundcloud')
                 AND (SELECT COUNT(*) FROM copy o WHERE o.recording_id = r.id) = 1
                 AND (SELECT COUNT(*) FROM artist_credit_part o WHERE o.credit_id = r.credit_id) = 1
                 AND NOT EXISTS (SELECT 1 FROM track t JOIN release e ON e.id = t.release_id WHERE t.recording_id = r.id AND e.owned = 1)
                 AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'recording' AND o.id = r.id)
               ORDER BY c.id"#
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().filter_map(|r| upload(&r.provider, &r.key, r.title, r.artist, r.duration_ms)).collect())
    }

    /// The songs an artist is known to have, to read an upload's text by ([`read_as_known`]).
    pub async fn songs_known_of(&self, artist: &str) -> Result<Vec<String>> {
        let mut conn = self.reader().acquire().await?;
        songs_of(&mut conn, artist).await
    }

    /// Uploads that name no album and stand on an owned one because it is called like them (until
    /// 2026-12-16 a lone stream found the album of its name): no number, no file, one stream.
    pub async fn strays(&self) -> Result<Vec<NewStream>> {
        let rows = sqlx::query!(
            r#"SELECT c.provider AS "provider!: String", c.provider_ref AS "key!: String", t.title, n.text AS "album!: String",
                      p.credited_as AS "artist!: String", t.duration_ms
               FROM track t JOIN release r ON r.id = t.release_id AND r.owned = 1
               JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
               JOIN recording s ON s.id = t.recording_id AND s.owned = 0 AND s.mbid IS NULL
               JOIN copy c ON c.track_id = t.id AND c.kind = 'remote' AND c.provider IN ('youtube', 'soundcloud')
               JOIN artist_credit_part p ON p.credit_id = t.credit_id
               WHERE t.position IS NULL
                 AND (SELECT COUNT(*) FROM copy o WHERE o.recording_id = s.id) = 1
                 AND (SELECT COUNT(*) FROM track o WHERE o.recording_id = s.id) = 1
                 AND (SELECT COUNT(*) FROM track o WHERE o.release_id = r.id) > 1
                 AND (SELECT COUNT(*) FROM artist_credit_part o WHERE o.credit_id = t.credit_id) = 1
                 AND NOT EXISTS (SELECT 1 FROM user_override o WHERE (o.entity = 'recording' AND o.id = s.id) OR (o.entity = 'track' AND o.id = t.id))
               ORDER BY t.id"#
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter(|r| NameKey::text(&r.title) == NameKey::text(&r.album))
            .filter_map(|r| upload(&r.provider, &r.key, r.title, r.artist, r.duration_ms))
            .collect())
    }

    /// An artist's songs that are only streamed and stand alone, as singles of their own name; the
    /// best stream of each.
    pub async fn lone_streams(&self, artist: &NameKey) -> Result<Vec<LoneStream>> {
        let artist = artist.as_str();
        let rows = sqlx::query!(
            r#"SELECT c.provider AS "provider!: String", c.provider_ref AS "key!: String", t.title, t.recording_id AS "recording!: i64",
                      ifnull(t.duration_ms, c.duration_ms) AS "duration: i64"
               FROM track t JOIN release r ON r.id = t.release_id AND r.owned = 0
               JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
               JOIN copy c ON c.id = (SELECT o.id FROM copy o WHERE o.track_id = t.id AND o.kind = 'remote' AND o.playable = 1
                                      ORDER BY o.pick_rank DESC, o.id LIMIT 1)
               WHERE t.credit_id IN (
                 SELECT p.credit_id FROM artist_alias a JOIN artist_credit_part p ON p.artist_id = a.artist_id WHERE a.key = ?)
                 AND lower(n.text) = lower(t.title)
               ORDER BY t.id"#,
            artist
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                Some(LoneStream {
                    stream: StreamRef::parse(ProviderId::parse(&r.provider)?, &r.key).ok()?,
                    recording: Id::from_raw(r.recording),
                    title: r.title,
                    duration_ms: r.duration.and_then(|d| u64::try_from(d).ok()),
                })
            })
            .collect())
    }

    /// An artist's songs here by their titles as printed, those with a file first.
    pub async fn song_titles(&self, artist: chorus_domain::id::ArtistId) -> Result<Vec<(Id<Recording>, String)>> {
        let artist = artist.raw();
        let rows = sqlx::query!(
            r#"SELECT r.id AS "recording!: i64", t.title FROM recording r JOIN track t ON t.recording_id = r.id
               WHERE r.credit_id IN (SELECT credit_id FROM artist_credit_part WHERE artist_id = ?)
               ORDER BY r.owned DESC, r.id, t.id"#,
            artist
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| (Id::from_raw(r.recording), r.title)).collect())
    }

    /// The track a stream is filed on.
    pub async fn track_of_stream(&self, stream: &StreamRef) -> Result<Option<Id<Track>>> {
        let mut conn = self.reader().acquire().await?;
        Ok(stream_copy(&mut conn, stream).await?.map(|m| m.track))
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
    use crate::identify::tests::{count, identify};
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

    #[tokio::test]
    async fn a_stream_named_wrongly_moves_under_its_right_name_with_everything_done_to_it() {
        let (store, _dir) = store().await;
        let single =
            |who: &str, title: &str| NewStream { album: None, year: None, ..hit("4IJI6soiQhI", who, title, 201_000) };
        let wrong = take(&store, &single("Touch Off", "UVERworld")).await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("u").unwrap(), true).await.unwrap();
        let key = crate::LikeKey { recording: Some(wrong.recording), text: None, recording_mbid: None };
        tx.set_like(user, &key, Some(Feeling::Love)).await.unwrap();
        let right = tx.replace_stream(&single("UVERworld", "Touch Off")).await.unwrap().unwrap();
        tx.settle_library().await.unwrap();
        assert_eq!(tx.replace_stream(&single("UVERworld", "Touch Off")).await.unwrap(), None, "already there");
        tx.commit().await.unwrap();
        let now = take(&store, &single("UVERworld", "Touch Off")).await;
        assert_eq!((now.recording, now.copy, now.placed), (right, wrong.copy, Placed::Known));
        let track = store.track(now.track).await.unwrap().unwrap();
        assert_eq!(
            (track.title.as_str(), track.artist.as_str(), track.album.as_str()),
            ("Touch Off", "UVERworld", "Touch Off")
        );
        assert!(store.track(wrong.track).await.unwrap().is_none_or(|t| t.recording == right));
        let kept = store.streams_to_keep().await.unwrap();
        assert_eq!(kept.len(), 1, "still loved");
    }

    #[tokio::test]
    async fn a_song_filed_alone_goes_onto_the_album_that_lists_it() {
        let (store, _dir) = store().await;
        let alone =
            take(&store, &NewStream { album: None, ..hit("4IJI6soiQhI", "Burial", "Archangel", 201_000) }).await;
        let listed = NewStream {
            place: TrackPlace { disc: None, number: Some(2) },
            ..hit("4IJI6soiQhI", "Burial", "Archangel", 201_000)
        };
        let now = take(&store, &listed).await;
        assert_eq!((now.recording, now.copy), (alone.recording, alone.copy));
        let row = store.track(now.track).await.unwrap().unwrap();
        assert_eq!((row.album.as_str(), row.number), ("Untrue", Some(2)));
        assert_eq!(take(&store, &listed).await.track, now.track, "once");
        // The single's own stream is the single's; the song is one, and usually the album's.
        let single = NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, "S6xFAJoDCns").unwrap(),
            album: Some("Archangel".into()),
            place: TrackPlace { disc: None, number: Some(1) },
            ..hit("4IJI6soiQhI", "Burial", "Archangel", 201_000)
        };
        let single = take(&store, &single).await;
        assert_eq!(single.recording, now.recording);
        assert_eq!(store.track(single.track).await.unwrap().unwrap().album, "Archangel");
        let usual = store.playable_tracks(&[now.recording]).await.unwrap().remove(&now.recording).unwrap();
        assert_eq!(usual.album, "Untrue");
        // Heard alone again, it stays on its album.
        let again =
            take(&store, &NewStream { album: None, ..hit("4IJI6soiQhI", "Burial", "Archangel", 201_000) }).await;
        assert_eq!(again.track, now.track);
    }

    #[tokio::test]
    async fn an_upload_called_like_an_owned_album_leaves_it() {
        let (store, _dir) = store().await;
        add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        assert_eq!(store.strays().await.unwrap(), []);
        // As it was filed before: on the album of its name.
        let upload = NewStream {
            stream: StreamRef::parse(ProviderId::SoundCloud, "132761225").unwrap(),
            ..hit("4IJI6soiQhI", "Burial", "Untrue", 169_000)
        };
        let was = take(&store, &upload).await;
        let stray = store.strays().await.unwrap().remove(0);
        let mut tx = store.write().await.unwrap();
        assert!(tx.replace_stream(&stray).await.unwrap().is_some());
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.strays().await.unwrap(), []);
        let now = take(&store, &upload).await;
        assert_eq!(now.copy, was.copy);
        let album = store.tracks_page(10, 0).await.unwrap().remove(0).album_id;
        assert_eq!(store.album_tracks(album).await.unwrap().len(), 1, "the album has its own song only");
    }

    /// A stream of an album called Untrue, at its place.
    fn listed(n: u32, title: &str) -> NewStream {
        NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, &format!("aaaaaaaaaa{n}")).unwrap(),
            place: TrackPlace { disc: Some(1), number: Some(n) },
            ..hit("4IJI6soiQhI", "Burial", title, 201_000)
        }
    }

    async fn album_of(store: &Store, m: Materialised) -> Id<Release> {
        store.track(m.track).await.unwrap().unwrap().album_id
    }

    /// Still Fools (owner, 2026-12-23): an artist's streamed album with the name of an owned one, but
    /// other songs, stood mixed with it.
    #[tokio::test]
    async fn another_album_of_the_same_name_is_a_release_of_its_own() {
        let (store, _dir) = store().await;
        let (_, ours) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        add_file(&store, &file("a/2.mp3", "Near Dark", 2, Codec::Mp3)).await;
        let ours = store.track(ours).await.unwrap().unwrap().album_id;
        let first = take(&store, &listed(2, "Loner")).await;
        let other = album_of(&store, first).await;
        assert_ne!(other, ours);
        // Its next songs find it, also at a place nobody holds on ours.
        for (n, title) in [(1, "Kindred"), (3, "Ashtray Wasp")] {
            let m = take(&store, &listed(n, title)).await;
            assert_eq!(album_of(&store, m).await, other, "{title}");
        }
        assert_eq!(take(&store, &listed(2, "Loner")).await.track, first.track);
        // One that stood alone joins it too.
        let alone = take(&store, &NewStream { album: None, ..listed(4, "Truant") }).await;
        assert_ne!(album_of(&store, alone).await, other);
        let now = take(&store, &listed(4, "Truant")).await;
        assert_eq!(album_of(&store, now).await, other);
        identify(&store).await;
        const GROUPS: &str =
            "SELECT COUNT(DISTINCT r.release_group_id) FROM release r JOIN track t ON t.release_id = r.id";
        assert_eq!(count(&store, GROUPS).await, 2, "no edition of it");
        assert_eq!(store.album_tracks(ours).await.unwrap().len(), 2);
        assert_eq!(store.album_tracks(other).await.unwrap().len(), 4);
    }

    #[tokio::test]
    async fn a_fuller_edition_in_another_order_joins_the_owned_album() {
        let (store, _dir) = store().await;
        let (_, ours) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        add_file(&store, &file("a/2.mp3", "Near Dark", 2, Codec::Mp3)).await;
        let ours = store.track(ours).await.unwrap().unwrap().album_id;
        let songs = ["Untitled", "Shell of Light", "Archangel", "Near Dark"];
        let mut tx = store.write().await.unwrap();
        for (n, title) in (1..).zip(songs) {
            tx.materialise_listed(&listed(n, title), &songs).await.unwrap();
        }
        tx.commit().await.unwrap();
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 1);
        assert_eq!(store.album_tracks(ours).await.unwrap().len(), 4);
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
