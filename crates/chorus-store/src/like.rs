//! Likes and stars (tables `liked` and `star`; the model is docs/design/SCROBBLES.md §Likes: an
//! album star is on the release group).
//!
//! One row per user and target: a library recording, or (while unlinked) a text key or a bare
//! recording MBID. The store keeps that uniqueness inside the write transaction (the migration
//! says why it isn't an index). Every like keeps its text, so a rescan that drops the recording
//! leaves an unlinked like that links again later instead of losing it.
//!
//! Change log: a like of a library recording is `Change::Like` (private, scope `playlists`);
//! unlinked likes aren't logged (no client can show them). Stars are `AlbumStar`/`ArtistStar`.
//! Setting a like that changed also queues a feedback job for each enabled sink
//! ([`WriteTx::queue_job`]); setting the same feeling again queues nothing.

use std::collections::HashMap;

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Recording;
use chorus_domain::id::{ArtistId, Id, Mbid, RecordingId, ReleaseGroupId, ReleaseId, TrackId, UserId};
use chorus_domain::like::Feeling;
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::outbox::{Job, Sink};
use chorus_domain::rating::{Stars, Target};
use chorus_domain::time::UnixMs;

use crate::merge::{Journal, Mark};
use crate::{Result, Store, StoreError, WriteTx};

fn corrupt(column: &'static str, value: impl Into<String>) -> StoreError {
    StoreError::Corrupt { table: "liked", column, value: value.into() }
}

/// Whether a like change is also queued for the user's scrobble services.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Forward {
    Sinks,
    Not,
}

/// What to like, as the store keeps it: the recording if known, and always whatever text and
/// MBID identify it outside the library (for linking later and for the services).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LikeKey {
    pub recording: Option<RecordingId>,
    pub text: Option<ListenText>,
    pub recording_mbid: Option<Mbid<Recording>>,
}

impl LikeKey {
    /// The outbox subject: what a newer wish replaces while a job is still queued.
    fn subject(&self) -> Option<String> {
        match (&self.recording, &self.text, &self.recording_mbid) {
            (Some(r), _, _) => Some(format!("recording:{}", r.raw())),
            (None, Some(t), _) => Some(format!("text:{}", t.key().as_str())),
            (None, None, Some(m)) => Some(format!("mbid:{m}")),
            (None, None, None) => None,
        }
    }
}

/// A stored like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredLike {
    pub feeling: Feeling,
    pub recording: Option<RecordingId>,
    pub artist: Option<String>,
    pub title: Option<String>,
    pub release: Option<String>,
    pub recording_mbid: Option<Mbid<Recording>>,
    pub updated_at: UnixMs,
}

/// An unlinked like, for the relink sweep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlinkedLike {
    pub id: i64,
    pub text: Option<ListenText>,
    pub recording_mbid: Option<Mbid<Recording>>,
}

/// What [`WriteTx::set_like`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LikeSet {
    /// The feeling before.
    pub before: Option<Feeling>,
    /// Whether anything changed (setting the same feeling again changes nothing).
    pub changed: bool,
}

/// A user's own marks as Subsonic shows them, on its ids: `starred` dates (tracks of loved
/// recordings, starred albums and artists) and `userRating`s. Album marks live on the release
/// group, so every edition (release) of the group carries them; a song's on its recording, so
/// every track of it does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Personal {
    pub tracks: HashMap<TrackId, UnixMs>,
    pub albums: HashMap<ReleaseId, UnixMs>,
    pub artists: HashMap<ArtistId, UnixMs>,
    pub track_ratings: HashMap<TrackId, Stars>,
    pub album_ratings: HashMap<ReleaseId, Stars>,
    pub artist_ratings: HashMap<ArtistId, Stars>,
}

fn mbid(v: Option<String>) -> Result<Option<Mbid<Recording>>> {
    v.map(|s| Mbid::parse(&s).map_err(|_| corrupt("recording_mbid", s))).transpose()
}

fn feeling(v: &str) -> Result<Feeling> {
    Feeling::parse(v).ok_or_else(|| corrupt("feeling", v))
}

impl Store {
    /// The user's likes, newest first.
    pub async fn likes(&self, user: UserId, limit: u32) -> Result<Vec<StoredLike>> {
        self.likes_after(user, 0, limit).await
    }

    /// The user's likes after the first `skip`, newest first.
    pub async fn likes_after(&self, user: UserId, skip: u32, limit: u32) -> Result<Vec<StoredLike>> {
        let (u, skip, limit) = (user.raw(), i64::from(skip), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT feeling, recording_id, artist, title, release, recording_mbid, updated_at
               FROM liked WHERE user_id = ? ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?"#,
            u,
            limit,
            skip
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(StoredLike {
                    feeling: feeling(&r.feeling)?,
                    recording: r.recording_id.map(Id::from_raw),
                    artist: r.artist,
                    title: r.title,
                    release: r.release,
                    recording_mbid: mbid(r.recording_mbid)?,
                    updated_at: UnixMs(r.updated_at),
                })
            })
            .collect()
    }

    /// How the user feels about a library recording.
    pub async fn feeling_about(&self, user: UserId, recording: RecordingId) -> Result<Option<Feeling>> {
        let (u, r) = (user.raw(), recording.raw());
        let f = sqlx::query_scalar!("SELECT feeling FROM liked WHERE user_id = ? AND recording_id = ? LIMIT 1", u, r)
            .fetch_optional(self.reader())
            .await?;
        f.as_deref().map(feeling).transpose()
    }

    /// The recording a library track is.
    pub async fn recording_of_track(&self, track: TrackId) -> Result<Option<RecordingId>> {
        let t = track.raw();
        let r = sqlx::query_scalar!(r#"SELECT recording_id AS "r!: i64" FROM track WHERE id = ?"#, t)
            .fetch_optional(self.reader())
            .await?;
        Ok(r.map(Id::from_raw))
    }

    /// A library recording as the text of a like: the first track's facts (title, credit, album,
    /// MBID). `None` when the recording is gone.
    pub async fn recording_text(&self, recording: RecordingId) -> Result<Option<ListenText>> {
        let r = recording.raw();
        let track =
            sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM track WHERE recording_id = ? ORDER BY id LIMIT 1"#, r)
                .fetch_optional(self.reader())
                .await?;
        let Some(track) = track else { return Ok(None) };
        Ok(self.track_listen_facts(Id::from_raw(track)).await?.map(|f| f.text))
    }

    /// The user's newest private change (0 if none): one entry of `change_by_user`. Anything that
    /// changes [`Self::personal`]'s answer for them logs one (a like, a star, a rating), so it keys
    /// a cache of it, together with the library generation (a new track of a loved recording).
    pub async fn user_change_seq(&self, user: UserId) -> Result<i64> {
        let u = user.raw();
        Ok(sqlx::query_scalar!(
            r#"SELECT seq AS "seq!: i64" FROM change WHERE user_id = ? ORDER BY seq DESC LIMIT 1"#,
            u
        )
        .fetch_optional(self.reader())
        .await?
        .unwrap_or(0))
    }

    /// Everything the user starred and rated, for Subsonic's `starred` and `userRating` fields
    /// and `getStarred2`.
    pub async fn personal(&self, user: UserId) -> Result<Personal> {
        let u = user.raw();
        let tracks = sqlx::query!(
            r#"SELECT t.id AS "track!: i64", l.updated_at FROM liked l JOIN track t ON t.recording_id = l.recording_id
               WHERE l.user_id = ? AND l.feeling = 'love'"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        // Every edition of a starred group shows as starred.
        let albums = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", s.starred_at FROM star s JOIN release r ON r.release_group_id = s.release_group_id
               WHERE s.user_id = ?"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        let artists = sqlx::query!(
            r#"SELECT artist_id AS "id!: i64", starred_at FROM star WHERE user_id = ? AND artist_id IS NOT NULL"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        let ratings = sqlx::query!(
            r#"SELECT 'track' AS "kind!: String", t.id AS "id!: i64", r.stars AS "stars!: i64"
                 FROM rating r JOIN track t ON t.recording_id = r.recording_id WHERE r.user_id = ?1
               UNION ALL
               SELECT 'album', rel.id, r.stars FROM rating r JOIN release rel ON rel.release_group_id = r.release_group_id
                WHERE r.user_id = ?1
               UNION ALL
               SELECT 'artist', r.artist_id, r.stars FROM rating r WHERE r.user_id = ?1 AND r.artist_id IS NOT NULL"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        let mut p = Personal {
            tracks: tracks.into_iter().map(|r| (Id::from_raw(r.track), UnixMs(r.updated_at))).collect(),
            albums: albums.into_iter().map(|r| (Id::from_raw(r.id), UnixMs(r.starred_at))).collect(),
            artists: artists.into_iter().map(|r| (Id::from_raw(r.id), UnixMs(r.starred_at))).collect(),
            ..Personal::default()
        };
        for r in ratings {
            let stars = u8::try_from(r.stars).ok().and_then(Stars::new).ok_or_else(|| StoreError::Corrupt {
                table: "rating",
                column: "stars",
                value: r.stars.to_string(),
            })?;
            match r.kind.as_str() {
                "track" => p.track_ratings.insert(Id::from_raw(r.id), stars),
                "album" => p.album_ratings.insert(Id::from_raw(r.id), stars),
                "artist" => p.artist_ratings.insert(Id::from_raw(r.id), stars),
                other => return Err(StoreError::Corrupt { table: "rating", column: "kind", value: other.to_owned() }),
            };
        }
        Ok(p)
    }

    /// The names of what the user starred, newest first: an album with its artists, or an artist alone.
    pub async fn starred_names(&self, user: UserId) -> Result<Vec<(Option<String>, String, UnixMs)>> {
        let rows: Vec<(Option<String>, String, i64)> = sqlx::query_as(
            "SELECT (SELECT a.text FROM main.release r JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
                      WHERE r.release_group_id = g.id ORDER BY r.id = g.default_release_id DESC, r.id LIMIT 1),
                    ifnull(CASE WHEN g.id IS NOT NULL
                           THEN (SELECT group_concat(p.credited_as || p.join_phrase, '' ORDER BY p.position)
                                   FROM artist_credit_part p WHERE p.credit_id = g.credit_id)
                           ELSE (SELECT n.text FROM artist_alias n WHERE n.artist_id = s.artist_id AND n.is_primary = 1 LIMIT 1) END, ''),
                    s.starred_at
             FROM star s LEFT JOIN release_group g ON g.id = s.release_group_id
             WHERE s.user_id = ? ORDER BY s.starred_at DESC, s.rowid DESC",
        )
        .bind(user.raw())
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(album, artist, at)| (album, artist, UnixMs(at))).collect())
    }

    /// The user's album and artist stars, newest first: each a [`Target::ReleaseGroup`] or a
    /// [`Target::Artist`] (songs are liked, not starred: [`Store::likes`]).
    pub async fn stars(&self, user: UserId) -> Result<Vec<(Target, UnixMs)>> {
        let u = user.raw();
        let rows = sqlx::query!(
            "SELECT release_group_id, artist_id, starred_at FROM star WHERE user_id = ? ORDER BY starred_at DESC, rowid DESC",
            u
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let target = match (r.release_group_id, r.artist_id) {
                    (Some(g), None) => Target::ReleaseGroup(Id::from_raw(g)),
                    (None, Some(a)) => Target::Artist(Id::from_raw(a)),
                    (g, a) => {
                        return Err(StoreError::Corrupt {
                            table: "star",
                            column: "target",
                            value: format!("{g:?}/{a:?}"),
                        });
                    }
                };
                Ok((target, UnixMs(r.starred_at)))
            })
            .collect()
    }

    /// Likes not linked to a library recording, oldest first (the relink sweep after a scan).
    /// `after`: the id of the last one of the page before (0: from the start).
    pub async fn unlinked_likes(&self, user: UserId, after: i64, limit: u32) -> Result<Vec<UnlinkedLike>> {
        let (u, limit) = (user.raw(), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", artist, title, release, recording_mbid FROM liked
               WHERE user_id = ? AND recording_id IS NULL AND id > ? ORDER BY id LIMIT ?"#,
            u,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let mbid = mbid(r.recording_mbid)?;
                let text = match (r.artist, r.title) {
                    (Some(a), Some(t)) => {
                        let mut text = ListenText::new(&a, &t, r.release.as_deref())
                            .map_err(|e| corrupt("artist/title", e.to_string()))?;
                        text.recording_mbid = mbid;
                        Some(text)
                    }
                    _ => None,
                };
                Ok(UnlinkedLike { id: r.id, text, recording_mbid: mbid })
            })
            .collect()
    }

    /// Users with unlinked likes (the sweep after a scan).
    pub async fn users_with_unlinked_likes(&self) -> Result<Vec<UserId>> {
        let ids = sqlx::query_scalar!(
            r#"SELECT DISTINCT user_id AS "u!: i64" FROM liked WHERE recording_id IS NULL ORDER BY user_id"#
        )
        .fetch_all(self.reader())
        .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }
}

/// The row a like target is stored in, if any: by recording, else by text key, else by MBID
/// (the last two only among unlinked rows).
struct Existing {
    id: i64,
    feeling: Feeling,
}

impl WriteTx {
    async fn find_like(&mut self, user: UserId, key: &LikeKey) -> Result<Option<Existing>> {
        let u = user.raw();
        let row = if let Some(r) = key.recording {
            let r = r.raw();
            sqlx::query!(
                r#"SELECT id AS "id!: i64", feeling FROM liked WHERE user_id = ? AND recording_id = ? ORDER BY updated_at DESC LIMIT 1"#,
                u,
                r
            )
            .fetch_optional(self.conn())
            .await?
            .map(|r| (r.id, r.feeling))
        } else if let Some(t) = &key.text {
            let k = t.key();
            let k = k.as_str();
            sqlx::query!(
                r#"SELECT id AS "id!: i64", feeling FROM liked WHERE user_id = ? AND recording_id IS NULL AND messy_key = ?
                   ORDER BY updated_at DESC LIMIT 1"#,
                u,
                k
            )
            .fetch_optional(self.conn())
            .await?
            .map(|r| (r.id, r.feeling))
        } else if let Some(m) = key.recording_mbid {
            let m = m.to_string();
            sqlx::query!(
                r#"SELECT id AS "id!: i64", feeling FROM liked WHERE user_id = ? AND recording_id IS NULL AND messy_key IS NULL
                   AND recording_mbid = ? ORDER BY updated_at DESC LIMIT 1"#,
                u,
                m
            )
            .fetch_optional(self.conn())
            .await?
            .map(|r| (r.id, r.feeling))
        } else {
            None
        };
        row.map(|(id, f)| Ok(Existing { id, feeling: feeling(&f)? })).transpose()
    }

    /// How `user` feels about `key` now (inside the transaction, so a decision based on it holds).
    pub async fn feeling_of(&mut self, user: UserId, key: &LikeKey) -> Result<Option<Feeling>> {
        Ok(self.find_like(user, key).await?.map(|e| e.feeling))
    }

    /// Set how `user` feels about `key` (`None` clears it). A change is logged (for a library
    /// recording) and queued as feedback for every sink the user forwards to; an unlinked like
    /// with the same text is folded into a recording like. A `key` naming nothing is refused as
    /// corrupt input (the services layer never builds one).
    /// The change goes into the user's own journal (`mark.rs`) when it is about a library recording.
    pub async fn set_like(&mut self, user: UserId, key: &LikeKey, wish: Option<Feeling>) -> Result<LikeSet> {
        self.set_like_as(user, key, wish, Journal::Write, Forward::Sinks).await
    }

    /// [`Self::set_like`] without queuing feedback: likes brought in from elsewhere (a playlist's
    /// songs made likes at once) would otherwise reach ListenBrainz and Last.fm as a flood of loves.
    pub async fn set_like_here_only(&mut self, user: UserId, key: &LikeKey, wish: Option<Feeling>) -> Result<LikeSet> {
        self.set_like_as(user, key, wish, Journal::Write, Forward::Not).await
    }

    pub(crate) async fn set_like_as(
        &mut self,
        user: UserId,
        key: &LikeKey,
        wish: Option<Feeling>,
        journal: Journal,
        forward: Forward,
    ) -> Result<LikeSet> {
        let subject = key.subject().ok_or_else(|| corrupt("target", "a like without recording, text or MBID"))?;
        let existing = self.find_like(user, key).await?;
        let before = existing.as_ref().map(|e| e.feeling);
        if before == wish {
            return Ok(LikeSet { before, changed: false });
        }
        let (u, now) = (user.raw(), self.now().0);
        match (wish, existing) {
            (None, Some(e)) => {
                sqlx::query!("DELETE FROM liked WHERE id = ?", e.id).execute(self.conn()).await?;
            }
            (Some(f), Some(e)) => {
                let f = f.as_str();
                sqlx::query!("UPDATE liked SET feeling = ?, updated_at = ? WHERE id = ?", f, now, e.id)
                    .execute(self.conn())
                    .await?;
            }
            (Some(f), None) => {
                let rec = key.recording.map(Id::raw);
                let k = key.text.as_ref().map(|t| t.key().as_str().to_owned());
                let (artist, title, release) = match &key.text {
                    Some(t) => (Some(t.artist()), Some(t.title()), t.release()),
                    None => (None, None, None),
                };
                let m = key.recording_mbid.map(|m| m.to_string());
                let f = f.as_str();
                sqlx::query!(
                    r#"INSERT INTO liked (user_id, recording_id, messy_key, artist, title, release, recording_mbid, feeling,
                                          created_at, updated_at)
                       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
                    u,
                    rec,
                    k,
                    artist,
                    title,
                    release,
                    m,
                    f,
                    now,
                    now
                )
                .execute(self.conn())
                .await?;
            }
            // Both none is "unchanged", answered above.
            (None, None) => return Ok(LikeSet { before, changed: false }),
        }
        if let (Some(_), Some(t)) = (key.recording, &key.text) {
            // An earlier like of the same text (made before the track was in the library) is
            // the same wish about the same thing: the recording like replaces it.
            let k = t.key();
            let k = k.as_str();
            sqlx::query!("DELETE FROM liked WHERE user_id = ? AND recording_id IS NULL AND messy_key = ?", u, k)
                .execute(self.conn())
                .await?;
        }
        if let Some(recording) = key.recording {
            let op = if wish.is_some() { Op::Upsert } else { Op::Delete };
            self.record(Change::Like { user, recording, op });
            if journal == Journal::Write {
                self.journal_mark(user, Mark::Like { recording, before, after: wish }, None).await?;
            }
        }
        if forward == Forward::Sinks {
            self.queue_feedback(user, key, &subject, wish).await?;
        }
        Ok(LikeSet { before, changed: true })
    }

    /// Queue a like change for each of the user's enabled scrobble services.
    async fn queue_feedback(
        &mut self,
        user: UserId,
        key: &LikeKey,
        subject: &str,
        wish: Option<Feeling>,
    ) -> Result<()> {
        let mut recording_mbid = key.recording_mbid.or_else(|| key.text.as_ref().and_then(|t| t.recording_mbid));
        if recording_mbid.is_none() {
            recording_mbid = self.mb_match(user, key).await?;
        }
        let job = Job::Feedback {
            feeling: wish,
            recording_mbid,
            artist: key.text.as_ref().map(|t| t.artist().to_owned()),
            title: key.text.as_ref().map(|t| t.title().to_owned()),
        };
        self.queue_job_for_enabled(user, subject, &job).await?;
        Ok(())
    }

    /// Link an unlinked like to a library recording (the sweep found it). If the user already
    /// has a like of that recording, the newer of the two wins and the other row goes.
    pub async fn link_like(&mut self, user: UserId, like: i64, recording: RecordingId) -> Result<bool> {
        let (u, r) = (user.raw(), recording.raw());
        let mine =
            sqlx::query!("SELECT updated_at FROM liked WHERE id = ? AND user_id = ? AND recording_id IS NULL", like, u)
                .fetch_optional(self.conn())
                .await?;
        let Some(mine) = mine else { return Ok(false) };
        let other = sqlx::query!(
            r#"SELECT id AS "id!: i64", updated_at FROM liked WHERE user_id = ? AND recording_id = ?"#,
            u,
            r
        )
        .fetch_optional(self.conn())
        .await?;
        match other {
            Some(o) if o.updated_at >= mine.updated_at => {
                sqlx::query!("DELETE FROM liked WHERE id = ?", like).execute(self.conn()).await?;
                return Ok(false);
            }
            Some(o) => {
                sqlx::query!("DELETE FROM liked WHERE id = ?", o.id).execute(self.conn()).await?;
            }
            None => {}
        }
        sqlx::query!("UPDATE liked SET recording_id = ? WHERE id = ?", r, like).execute(self.conn()).await?;
        self.record(Change::Like { user, recording, op: Op::Upsert });
        self.tell_lb_about_linked_like(user, like, recording).await?;
        Ok(true)
    }

    /// [`Self::link_like`] for an automatic match (the relink sweep): refused when a person keeps
    /// the like's text unlinked (`listen_link_block`), as the listens of that text are. Checked in
    /// this transaction, so an unlink made meanwhile holds.
    pub async fn link_like_found(&mut self, user: UserId, like: i64, recording: RecordingId) -> Result<bool> {
        let u = user.raw();
        let key = sqlx::query_scalar!("SELECT messy_key FROM liked WHERE id = ? AND user_id = ?", like, u)
            .fetch_optional(self.conn())
            .await?
            .flatten();
        if let Some(k) = key {
            let k = MessyKey::from_stored(&k).ok_or_else(|| corrupt("messy_key", &k))?;
            if self.kept_unlinked(user, &k).await? {
                return Ok(false);
            }
        }
        self.link_like(user, like, recording).await
    }

    /// A like just linked to `recording`: if ListenBrainz couldn't have it right (the like had
    /// no MBID, so its feedback was refused, or another one), queue feedback by the recording's
    /// MBID. Last.fm loves are by text, which didn't change, so Last.fm hears nothing new.
    async fn tell_lb_about_linked_like(&mut self, user: UserId, like: i64, recording: RecordingId) -> Result<()> {
        let r = recording.raw();
        let row = sqlx::query!(
            r#"SELECT l.feeling, l.recording_mbid, l.artist, l.title, rec.mbid AS "rec_mbid?: String"
               FROM liked l JOIN recording rec ON rec.id = ? WHERE l.id = ?"#,
            r,
            like
        )
        .fetch_optional(self.conn())
        .await?;
        let Some(row) = row else { return Ok(()) };
        let Some(now_known) = mbid(row.rec_mbid)? else { return Ok(()) };
        if mbid(row.recording_mbid)? == Some(now_known) {
            return Ok(());
        }
        let job = Job::Feedback {
            feeling: Some(feeling(&row.feeling)?),
            recording_mbid: Some(now_known),
            artist: row.artist,
            title: row.title,
        };
        self.queue_job_for_protocol(user, Sink::ListenBrainz, &format!("recording:{r}"), &job).await?;
        Ok(())
    }

    /// The recording MusicBrainz said this is: by its text, else by the texts `user`'s listens of
    /// it came with, the best match first.
    async fn mb_match(&mut self, user: UserId, key: &LikeKey) -> Result<Option<Mbid<Recording>>> {
        let (u, r) = (user.raw(), key.recording.map(RecordingId::raw));
        let text = key.text.as_ref().map(ListenText::key);
        let k = text.as_ref().map(MessyKey::as_str);
        let found = sqlx::query_scalar!(
            r#"SELECT m.recording_mbid FROM mb_lookup m
               WHERE m.outcome = 'matched' AND m.messy_key IN (
                   SELECT ?1 UNION SELECT k.messy_key FROM listen_link k WHERE k.user_id = ?2 AND k.recording_id = ?3)
               ORDER BY m.messy_key = ?1 DESC, m.score DESC, m.messy_key LIMIT 1"#,
            k,
            u,
            r
        )
        .fetch_optional(self.conn())
        .await?;
        mbid(found.flatten())
    }

    /// MusicBrainz just said which recording this text is. ListenBrainz takes a love by its MBID
    /// only: everybody's likes of the text it was not told about for want of one are sent again.
    /// Those that were never to leave chorus have no such job, and stay.
    pub(crate) async fn tell_lb_about_match(&mut self, key: &MessyKey, found: Mbid<Recording>) -> Result<()> {
        let k = key.as_str();
        let rows = sqlx::query!(
            r#"SELECT l.user_id AS "user!: i64", l.recording_id AS "recording?: i64", l.feeling, l.artist, l.title
               FROM user u CROSS JOIN liked l ON l.user_id = u.id
               WHERE ((l.recording_id IS NULL AND l.messy_key = ?1) OR l.recording_id =
                      (SELECT k.recording_id FROM listen_link k WHERE k.user_id = u.id AND k.messy_key = ?1))
                 AND EXISTS (SELECT 1 FROM scrobble_account a JOIN sink_job j ON j.account_id = a.id
                             WHERE a.user_id = l.user_id AND j.protocol = 'listenbrainz' AND j.kind = 'feedback'
                               AND j.state != 'sent' AND json_extract(j.body, '$.recording_mbid') IS NULL
                               AND j.subject IN ('text:' || l.messy_key, 'recording:' || l.recording_id))"#,
            k
        )
        .fetch_all(self.conn())
        .await?;
        for row in rows {
            let subject = row.recording.map_or_else(|| format!("text:{k}"), |r| format!("recording:{r}"));
            let job = Job::Feedback {
                feeling: Some(feeling(&row.feeling)?),
                recording_mbid: Some(found),
                artist: row.artist,
                title: row.title,
            };
            self.queue_job_for_protocol(Id::from_raw(row.user), Sink::ListenBrainz, &subject, &job).await?;
        }
        Ok(())
    }

    /// Move the likes that followed `key`'s link from `from` to `to` (a person relinked the key)
    /// or make them unlinked again (`to` = `None`, the link was removed). ListenBrainz is told:
    /// the feedback on `from`'s MBID is removed, and `to`'s gets it (via [`Self::link_like`]).
    /// Returns how many likes moved.
    pub(crate) async fn move_key_likes(
        &mut self,
        user: UserId,
        key: &MessyKey,
        from: RecordingId,
        to: Option<RecordingId>,
    ) -> Result<u64> {
        let (u, k, f) = (user.raw(), key.as_str(), from.raw());
        let rows = sqlx::query!(
            r#"SELECT l.id AS "id!: i64", l.artist, l.title, rec.mbid AS "rec_mbid?: String"
               FROM liked l JOIN recording rec ON rec.id = l.recording_id
               WHERE l.user_id = ? AND l.messy_key = ? AND l.recording_id = ?"#,
            u,
            k,
            f
        )
        .fetch_all(self.conn())
        .await?;
        for row in &rows {
            sqlx::query!("UPDATE liked SET recording_id = NULL WHERE id = ?", row.id).execute(self.conn()).await?;
            self.record(Change::Like { user, recording: from, op: Op::Delete });
            if let Some(m) = mbid(row.rec_mbid.clone())? {
                let job = Job::Feedback {
                    feeling: None,
                    recording_mbid: Some(m),
                    artist: row.artist.clone(),
                    title: row.title.clone(),
                };
                self.queue_job_for_protocol(user, Sink::ListenBrainz, &format!("recording:{f}"), &job).await?;
            }
            if let Some(to) = to {
                self.link_like(user, row.id, to).await?;
            }
        }
        Ok(rows.len() as u64)
    }

    /// Link every unlinked like of `user` with this text key (a listen's key was just linked).
    pub(crate) async fn link_likes_by_key(
        &mut self,
        user: UserId,
        key: &MessyKey,
        recording: RecordingId,
    ) -> Result<()> {
        let (u, k) = (user.raw(), key.as_str());
        let ids = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM liked WHERE user_id = ? AND recording_id IS NULL AND messy_key = ?"#,
            u,
            k
        )
        .fetch_all(self.conn())
        .await?;
        for id in ids {
            self.link_like(user, id, recording).await?;
        }
        Ok(())
    }

    /// Star an album (`true`) or take the star away. An album is a release group: any edition
    /// stars (or unstars) the whole group. Returns whether anything changed.
    pub async fn star_album(&mut self, user: UserId, release: ReleaseId, on: bool) -> Result<bool> {
        let r = release.raw();
        let group = sqlx::query_scalar!(r#"SELECT release_group_id AS "g!: i64" FROM release WHERE id = ?"#, r)
            .fetch_optional(self.conn())
            .await?;
        let Some(group) = group else { return Ok(false) };
        self.star_release_group(user, Id::from_raw(group), on).await
    }

    /// Star a release group (an album) or take the star away. Returns whether anything changed.
    pub async fn star_release_group(&mut self, user: UserId, group: ReleaseGroupId, on: bool) -> Result<bool> {
        self.star_release_group_as(user, group, on, Journal::Write).await
    }

    pub(crate) async fn star_release_group_as(
        &mut self,
        user: UserId,
        group: ReleaseGroupId,
        on: bool,
        journal: Journal,
    ) -> Result<bool> {
        let changed = self.set_star(user, Some(group), None, on).await?;
        if changed {
            self.record(Change::AlbumStar { user, group, op: Op::set(on) });
            if journal == Journal::Write {
                self.journal_mark(user, Mark::Star { target: Target::ReleaseGroup(group), on }, None).await?;
            }
        }
        Ok(changed)
    }

    /// Star an artist (`true`) or take the star away. Returns whether anything changed.
    pub async fn star_artist(&mut self, user: UserId, artist: ArtistId, on: bool) -> Result<bool> {
        self.star_artist_as(user, artist, on, Journal::Write).await
    }

    pub(crate) async fn star_artist_as(
        &mut self,
        user: UserId,
        artist: ArtistId,
        on: bool,
        journal: Journal,
    ) -> Result<bool> {
        let changed = self.set_star(user, None, Some(artist), on).await?;
        if changed {
            self.record(Change::ArtistStar { user, artist, op: Op::set(on) });
            if journal == Journal::Write {
                self.journal_mark(user, Mark::Star { target: Target::Artist(artist), on }, None).await?;
            }
        }
        Ok(changed)
    }

    /// The one `star` row for a target (exactly one of group and artist, the table's CHECK).
    async fn set_star(
        &mut self,
        user: UserId,
        group: Option<ReleaseGroupId>,
        artist: Option<ArtistId>,
        on: bool,
    ) -> Result<bool> {
        let (u, g, a, now) = (user.raw(), group.map(Id::raw), artist.map(Id::raw), self.now().0);
        let done = if on {
            sqlx::query!(
                "INSERT OR IGNORE INTO star (user_id, release_group_id, artist_id, starred_at) VALUES (?, ?, ?, ?)",
                u,
                g,
                a,
                now
            )
            .execute(self.conn())
            .await?
        } else {
            sqlx::query!("DELETE FROM star WHERE user_id = ? AND release_group_id IS ? AND artist_id IS ?", u, g, a)
                .execute(self.conn())
                .await?
        };
        Ok(done.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::device::DeviceKind;
    use chorus_domain::link::{Link, LinkMethod};
    use chorus_domain::listen::{ListenOrigin, NewListen};
    use chorus_domain::outbox::{Delivery, DeliveryState, Outcome, Sink};

    use super::*;
    use crate::sink::test_support::{account_of, add_account};
    use crate::testutil::{add_file, file, store};

    async fn owner(store: &Store) -> UserId {
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        add_account(&mut tx, u, Sink::ListenBrainz).await;
        add_account(&mut tx, u, Sink::LastFm).await;
        tx.commit().await.unwrap();
        u
    }

    async fn set(store: &Store, user: UserId, key: &LikeKey, f: Option<Feeling>) -> LikeSet {
        let mut tx = store.write().await.unwrap();
        let r = tx.set_like(user, key, f).await.unwrap();
        tx.commit().await.unwrap();
        r
    }

    fn text(title: &str) -> ListenText {
        ListenText::new("Burial", title, Some("Untrue")).unwrap()
    }

    #[tokio::test]
    async fn a_like_is_logged_queued_once_per_sink_and_coalesced() {
        let (store, _d) = store().await;
        let (rec, track) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let user = owner(&store).await;
        let key = LikeKey { recording: Some(rec), text: Some(text("Archangel")), recording_mbid: None };
        let seq = *store.subscribe().borrow();
        assert_eq!(set(&store, user, &key, Some(Feeling::Love)).await, LikeSet { before: None, changed: true });
        assert!(*store.subscribe().borrow() > seq, "Change::Like logged");
        assert!(!set(&store, user, &key, Some(Feeling::Love)).await.changed, "the same feeling again: nothing");
        assert_eq!(store.feeling_about(user, rec).await.unwrap(), Some(Feeling::Love));
        assert!(store.personal(user).await.unwrap().tracks.contains_key(&track));
        // Unlove before anything was sent: the queued job now says "none", still one job per sink.
        set(&store, user, &key, None).await;
        for sink in [Sink::ListenBrainz, Sink::LastFm] {
            let jobs = store.jobs(account_of(&store, user, sink).await).await.unwrap();
            assert_eq!(jobs.len(), 1, "{sink}: {jobs:?}");
            assert_eq!(jobs[0].subject, format!("recording:{}", rec.raw()));
            assert!(matches!(jobs[0].job, Job::Feedback { feeling: None, .. }));
        }
        assert_eq!(store.feeling_about(user, rec).await.unwrap(), None);
        assert_eq!(store.likes(user, 10).await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_job_sent_is_final_and_a_body_changed_in_flight_goes_again() {
        let (store, _d) = store().await;
        let (rec, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let user = owner(&store).await;
        let key = LikeKey { recording: Some(rec), text: Some(text("Archangel")), recording_mbid: None };
        set(&store, user, &key, Some(Feeling::Love)).await;
        let now = UnixMs(crate::now().0 + 1_000);
        let mut tx = store.write().await.unwrap();
        let claimed = tx.claim_due_jobs(Sink::ListenBrainz, now, 10, 300_000).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(claimed.len(), 1);
        // While the love is in flight the user unloves: the in-flight answer can't settle it.
        set(&store, user, &key, None).await;
        let sent = claimed[0].delivery.clone().after(Outcome::Accepted, now);
        let mut tx = store.write().await.unwrap();
        assert!(!tx.settle_job(claimed[0].id, claimed[0].version, &sent).await.unwrap());
        let again = tx.claim_due_jobs(Sink::ListenBrainz, UnixMs(now.0 + 1_000), 10, 300_000).await.unwrap();
        assert_eq!(again.len(), 1);
        assert!(matches!(again[0].job, Job::Feedback { feeling: None, .. }));
        assert!(tx.settle_job(again[0].id, again[0].version, &sent).await.unwrap());
        tx.commit().await.unwrap();
        // Sent is final: a new wish is a new job, and the old row is never touched again.
        set(&store, user, &key, Some(Feeling::Hate)).await;
        let jobs = store.jobs(account_of(&store, user, Sink::ListenBrainz).await).await.unwrap();
        assert_eq!(jobs.iter().map(|j| j.state).collect::<Vec<_>>(), [DeliveryState::Sent, DeliveryState::Pending]);
        let mut tx = store.write().await.unwrap();
        assert!(!tx.settle_job(jobs[0].id, again[0].version, &Delivery::new(now)).await.unwrap());
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn an_unlinked_like_links_when_its_text_does_and_survives_a_rescan() {
        let (store, _d) = store().await;
        let user = owner(&store).await;
        let key = LikeKey { recording: None, text: Some(text("Archangel")), recording_mbid: None };
        set(&store, user, &key, Some(Feeling::Love)).await;
        assert_eq!(store.unlinked_likes(user, 0, 10).await.unwrap().len(), 1);
        // The track arrives; a listen of that text gets linked: the like follows.
        let (rec, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let link = Link::new(rec, LinkMethod::LibraryText, "same artist and title").unwrap();
        assert!(tx.link_key(user, &text("Archangel").key(), &link).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.feeling_about(user, rec).await.unwrap(), Some(Feeling::Love));
        assert_eq!(store.unlinked_likes(user, 0, 10).await.unwrap().len(), 0);
        // A rescan drops the recording: the like stays, unlinked, with its text.
        let r = rec.raw();
        let mut tx = store.write().await.unwrap();
        sqlx::query!("DELETE FROM recording WHERE id = ?", r).execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        let loose = store.unlinked_likes(user, 0, 10).await.unwrap();
        assert_eq!(loose.len(), 1);
        assert_eq!(loose[0].text.as_ref().unwrap().title(), "Archangel");
    }

    #[tokio::test]
    async fn liking_the_recording_folds_in_an_earlier_text_like() {
        let (store, _d) = store().await;
        let (rec, _) = add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let user = owner(&store).await;
        set(
            &store,
            user,
            &LikeKey { recording: None, text: Some(text("Archangel")), recording_mbid: None },
            Some(Feeling::Hate),
        )
        .await;
        let key = LikeKey { recording: Some(rec), text: Some(text("Archangel")), recording_mbid: None };
        set(&store, user, &key, Some(Feeling::Love)).await;
        let likes = store.likes(user, 10).await.unwrap();
        assert_eq!(likes.len(), 1);
        assert_eq!((likes[0].recording, likes[0].feeling), (Some(rec), Feeling::Love));
    }

    #[tokio::test]
    async fn deleting_a_listen_queues_a_delete_only_where_it_was_acknowledged_and_possible() {
        let (store, _d) = store().await;
        let user = owner(&store).await;
        let mut tx = store.write().await.unwrap();
        let k = DeviceKind::Scrobbler;
        let pano = tx.create_device(user, "pano", k, k.default_scopes(), false).await.unwrap();
        let mut t = text("Archangel");
        t.duration = Some(chorus_domain::time::DurationMs(240_000));
        let l = NewListen {
            user,
            at: UnixMs(1_700_000_000_000),
            text: t,
            origin: ListenOrigin::External { client: pano },
            recording: None,
        };
        let id = tx.insert_listen(&l, None, None).await.unwrap().id().unwrap();
        tx.commit().await.unwrap();
        // Both services acknowledge it.
        let now = UnixMs(crate::now().0 + 1_000);
        let mut tx = store.write().await.unwrap();
        for sink in [Sink::ListenBrainz, Sink::LastFm] {
            let c = tx.claim_due(sink, now, 10, 1_000).await.unwrap();
            assert!(
                tx.settle(id, c[0].account, &c[0].delivery.clone().after(Outcome::Accepted, now), None).await.unwrap()
            );
        }
        tx.commit().await.unwrap();
        let mut tx = store.write().await.unwrap();
        let other = tx.create_user(&chorus_domain::user::UserName::parse("someone").unwrap(), false).await.unwrap();
        assert_eq!(tx.delete_listen(other, id).await.unwrap(), None, "only the owner's listen");
        let done = tx.delete_listen(user, id).await.unwrap().unwrap();
        tx.commit().await.unwrap();
        let protocols = |v: &[crate::AccountRef]| v.iter().map(|a| a.protocol).collect::<Vec<_>>();
        assert_eq!(protocols(&done.deleting_at), [Sink::ListenBrainz]);
        assert_eq!(protocols(&done.kept_at), [Sink::LastFm]);
        let jobs = store.jobs(account_of(&store, user, Sink::ListenBrainz).await).await.unwrap();
        assert!(
            matches!(&jobs[0].job, Job::DeleteListen { listened_at, title, .. } if listened_at.0 == 1_700_000_000_000 && title == "Archangel")
        );
        assert_eq!(store.jobs(account_of(&store, user, Sink::LastFm).await).await.unwrap().len(), 0);
        assert_eq!(store.recent_listens(user, crate::ListenRange::Latest, 10).await.unwrap().len(), 0);
    }

    /// An album star is on the release group: it follows a merge of two groups, and every
    /// edition of the group shows it.
    #[tokio::test]
    async fn an_album_star_covers_every_edition_and_follows_a_merge() {
        use crate::identify::tests::{identify, kate};
        let (store, _d) = store().await;
        // Both have all they should, a first song and nothing else: pieces of one album would become one.
        for (path, album, title, ms) in [
            ("Sync/KB/HoL/01.opus", "Hounds of Love", "Cloudbusting", 309_000),
            ("Sync/KB/HoL18/01.opus", "Hounds of Love (2018 Remaster)", "Cloudbusting - 2018 Remaster", 310_000),
        ] {
            let mut f = kate(path, album, title, ms);
            f.tags.track = Some(1);
            add_file(&store, &f).await;
        }
        let user = owner(&store).await;
        let releases: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM release ORDER BY id").fetch_all(store.reader()).await.unwrap();
        assert_eq!(releases.len(), 2);
        let mut tx = store.write().await.unwrap();
        assert!(tx.star_album(user, Id::from_raw(releases[1]), true).await.unwrap(), "the remaster's group");
        tx.commit().await.unwrap();
        assert_eq!(store.personal(user).await.unwrap().albums.len(), 1, "two groups before identify");
        assert_eq!(identify(&store).await.groups_merged, 1);
        let s = store.personal(user).await.unwrap();
        assert!(releases.iter().all(|r| s.albums.contains_key(&Id::from_raw(*r))), "both editions: {s:?}");
        let mut tx = store.write().await.unwrap();
        assert!(tx.star_album(user, Id::from_raw(releases[0]), false).await.unwrap(), "unstar from the other edition");
        tx.commit().await.unwrap();
        assert_eq!(store.personal(user).await.unwrap().albums.len(), 0);
    }

    #[tokio::test]
    async fn stars_on_albums_and_artists_are_kept_and_logged() {
        let (store, _d) = store().await;
        add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let user = owner(&store).await;
        let album = store.albums(crate::AlbumOrder::Newest, crate::Editions::Every, 0, 1).await.unwrap()[0].clone();
        let artist = album.artist_id.unwrap();
        let mut tx = store.write().await.unwrap();
        assert!(tx.star_album(user, album.id, true).await.unwrap());
        assert!(!tx.star_album(user, album.id, true).await.unwrap());
        assert!(tx.star_artist(user, artist, true).await.unwrap());
        assert_eq!(tx.pending_changes(), 2);
        tx.commit().await.unwrap();
        let s = store.personal(user).await.unwrap();
        assert!(s.albums.contains_key(&album.id) && s.artists.contains_key(&artist) && s.tracks.is_empty());
        let group = store.release_target(album.id).await.unwrap().unwrap();
        let listed: Vec<Target> = store.stars(user).await.unwrap().into_iter().map(|(t, _)| t).collect();
        assert_eq!(listed.len(), 2);
        assert!(listed.contains(&group) && listed.contains(&Target::Artist(artist)), "{listed:?}");
        let mut tx = store.write().await.unwrap();
        assert!(tx.star_album(user, album.id, false).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.personal(user).await.unwrap().albums.len(), 0);
    }
}
