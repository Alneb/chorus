//! Scrobbles: plays and their raw events, listens, links from text to recordings, and the
//! outbox (the model is docs/design/SCROBBLES.md).
//!
//! The rules live in chorus-domain (`judge`, `same_listen`, `LinkMethod::may_replace`,
//! `Delivery::after`); this module applies them inside write transactions, where the single
//! writer makes every check-then-write atomic.
//!
//! Change log: listens are private user data (`Change::Listen`, read scope `scrobble`), recorded on
//! insert and on every relink (a listen's recording changed). Raw play events and outbox states
//! are not synced: clients don't mirror them.

use chorus_domain::change::{Change, Op};
use chorus_domain::copy_rule::Network;
use chorus_domain::entity::{Artist, Recording, Release};
use chorus_domain::id::{
    DeviceId, Id, Isrc, ListenId, ListenUid, Mbid, RecordingId, ScrobbleAccountId, TrackId, Uid, UserId,
};

use crate::sink::{AccountRef, generation};
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::{
    EndReason, EventSeq, HANDOVER_WITHIN_MS, ImportSource, LONGEST_SONG, ListenFacts, ListenOrigin, ListenText,
    MAX_EVENTS_PER_PLAY, MAX_TEXT, MessyKey, NewListen, OriginKind, PlayEvent, PlayEventKind, PlayId, PlayVerdict,
    continues, judge, listens_in, same_listen,
};
use chorus_domain::outbox::{Delivery, DeliveryState, FailureClass, Job, Sink};
use chorus_domain::time::{DurationMs, Position, UnixMs};

use crate::{Result, Store, StoreError, WriteTx};

/// Duplicate detection looks this far either side of a new listen, at most. `same_listen` may
/// allow up to one track length across sources; tracks over an hour only dedup within the hour.
const DEDUP_HORIZON_MS: i64 = 3_600_000;

pub(crate) fn corrupt(table: &'static str, column: &'static str, value: impl Into<String>) -> StoreError {
    StoreError::Corrupt { table, column, value: value.into() }
}

fn ms(d: DurationMs) -> i64 {
    i64::try_from(d.0).unwrap_or(i64::MAX)
}

pub(crate) fn duration(v: Option<i64>) -> Option<DurationMs> {
    v.and_then(|v| u64::try_from(v).ok()).map(DurationMs)
}

// ───────────────────────────── text ─────────────────────────────

/// The stored columns of a listen's text, mapped back to a [`ListenText`] in one place.
pub(crate) struct RawText {
    pub(crate) artist: String,
    pub(crate) title: String,
    pub(crate) release: Option<String>,
    pub(crate) release_artist: Option<String>,
    pub(crate) track_number: Option<i64>,
    pub(crate) duration_ms: Option<i64>,
    pub(crate) recording_mbid: Option<String>,
    pub(crate) release_mbid: Option<String>,
    pub(crate) artist_mbids: String,
    pub(crate) isrc: Option<String>,
    pub(crate) client: Option<String>,
}

/// A [`RawText`] of a row with those columns (each query has its own row type).
macro_rules! raw_text {
    ($r:ident) => {
        $crate::scrobble::RawText {
            artist: $r.artist,
            title: $r.title,
            release: $r.release,
            release_artist: $r.release_artist,
            track_number: $r.track_number,
            duration_ms: $r.duration_ms,
            recording_mbid: $r.recording_mbid,
            release_mbid: $r.release_mbid,
            artist_mbids: $r.artist_mbids,
            isrc: $r.isrc,
            client: $r.client,
        }
    };
}
pub(crate) use raw_text;

fn mbid<T>(table: &'static str, column: &'static str, v: Option<String>) -> Result<Option<Mbid<T>>> {
    v.map(|s| Mbid::parse(&s).map_err(|_| corrupt(table, column, s))).transpose()
}

impl RawText {
    pub(crate) fn into_text(self, table: &'static str) -> Result<ListenText> {
        let mut t = ListenText::new(&self.artist, &self.title, self.release.as_deref())
            .map_err(|e| corrupt(table, "artist/title", e.to_string()))?;
        t.release_artist = self.release_artist;
        t.track_number = self.track_number.and_then(|n| u32::try_from(n).ok());
        t.duration = duration(self.duration_ms);
        t.recording_mbid = mbid::<Recording>(table, "recording_mbid", self.recording_mbid)?;
        t.release_mbid = mbid::<Release>(table, "release_mbid", self.release_mbid)?;
        let ids: Vec<String> =
            serde_json::from_str(&self.artist_mbids).map_err(|_| corrupt(table, "artist_mbids", &self.artist_mbids))?;
        t.artist_mbids = ids
            .into_iter()
            .map(|s| Mbid::<Artist>::parse(&s).map_err(|_| corrupt(table, "artist_mbids", s)))
            .collect::<Result<_>>()?;
        t.isrc = self.isrc.map(|s| Isrc::parse(&s).map_err(|_| corrupt(table, "isrc", s))).transpose()?;
        t.client = self.client;
        Ok(t)
    }
}

/// A tag's text cut to what a listen may hold ([`MAX_TEXT`]): a song that credits sixty artists is
/// played and loved like any other.
fn fitting(text: &str) -> String {
    text.trim().chars().take(MAX_TEXT).collect()
}

/// A library track as a listen's text, with the recording it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackListenFacts {
    pub track: TrackId,
    pub recording: RecordingId,
    pub text: ListenText,
}

// ───────────────────────────── plays ─────────────────────────────

/// Who played what, for [`WriteTx::append_play_events`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayHeader {
    pub user: UserId,
    pub device: DeviceId,
    pub play: PlayId,
    pub track: TrackId,
    /// The track's length (the rule needs it).
    pub duration: Option<DurationMs>,
}

/// Why events for a play were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayRefusal {
    /// The play id is already used by another device (UUIDs don't collide by accident).
    OtherDevice,
    /// The play is known with another song (recording): a play is one song.
    OtherTrack,
    /// An event names another play than the header.
    MixedPlays,
    /// The play would hold more than `MAX_EVENTS_PER_PLAY` events (nothing of this batch is
    /// stored: the caller drops the transaction).
    TooManyEvents,
}

/// Where a play stands after new events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayProgress {
    pub verdict: PlayVerdict,
    /// Listens the whole playthrough is worth: this play with those it took the song over from or
    /// handed it to (`continues`).
    pub listens: u32,
    /// Listens already made from the playthrough before these events.
    pub emitted: u32,
    /// When the playthrough started.
    pub since: Option<UnixMs>,
    /// Events that were new (the rest were resent).
    pub new_events: u32,
    /// The recording heard (it survives the copy: a rescan may drop the file, a merge moves it).
    pub recording: Option<RecordingId>,
    pub duration: Option<DurationMs>,
}

/// The columns of one stored event.
struct EventColumns {
    kind: &'static str,
    position: i64,
    to: Option<i64>,
    reason: Option<&'static str>,
}

fn columns(kind: PlayEventKind) -> EventColumns {
    let p = |p: Position| i64::try_from(p.0).unwrap_or(i64::MAX);
    let (position, to, reason) = match kind {
        PlayEventKind::Started { at } | PlayEventKind::Paused { at } | PlayEventKind::Resumed { at } => {
            (p(at), None, None)
        }
        PlayEventKind::Seeked { from, to } => (p(from), Some(p(to)), None),
        PlayEventKind::Ended { at, reason } => (p(at), None, Some(reason.as_str())),
    };
    EventColumns { kind: kind.name(), position, to, reason }
}

fn event_kind(kind: &str, position: i64, to: Option<i64>, reason: Option<&str>) -> Option<PlayEventKind> {
    let pos = |v: i64| u64::try_from(v).ok().map(Position);
    let at = pos(position)?;
    Some(match kind {
        "started" => PlayEventKind::Started { at },
        "paused" => PlayEventKind::Paused { at },
        "resumed" => PlayEventKind::Resumed { at },
        "seeked" => PlayEventKind::Seeked { from: at, to: pos(to?)? },
        "ended" => PlayEventKind::Ended { at, reason: EndReason::parse(reason?)? },
        _ => return None,
    })
}

// ───────────────────────────── listens ─────────────────────────────

/// What [`WriteTx::insert_listen`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenInsert {
    Inserted(ListenId),
    /// The same play was already stored (`same_listen`); nothing was written.
    Duplicate(ListenId),
    /// The user deleted this listen; a resubmission is ignored (`listen_tombstone`, Q15).
    Tombstoned,
}

impl ListenInsert {
    /// The stored listen this submission is, if any (none for a deleted one).
    pub const fn id(self) -> Option<ListenId> {
        match self {
            Self::Inserted(id) | Self::Duplicate(id) => Some(id),
            Self::Tombstoned => None,
        }
    }
}

/// A stored listen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredListen {
    pub id: ListenId,
    /// The public id the API names it by.
    pub uid: ListenUid,
    pub at: UnixMs,
    pub inserted_at: UnixMs,
    pub key: MessyKey,
    pub text: ListenText,
    pub origin: ListenOrigin,
    /// Through the key's link, if linked.
    pub recording: Option<RecordingId>,
    /// The name of the device that played or sent it (`None`: imported).
    pub device: Option<String>,
    /// How the play it was counted from went (`None`: counted elsewhere, or a play still going).
    pub play: Option<StoredPlay>,
}

/// How far a counted play went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredPlay {
    pub ended: Option<EndReason>,
    pub heard: DurationMs,
}

/// How one listen stands with one scrobble account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenDelivery {
    pub listen: ListenId,
    pub protocol: Sink,
    pub state: DeliveryState,
    /// Tries so far.
    pub attempts: u32,
    /// When it is tried again (`pending`).
    pub next_at: Option<UnixMs>,
    /// What the service said, when it refused.
    pub reason: Option<String>,
}

/// Which listens [`Store::recent_listens`] returns (ListenBrainz's `min_ts`/`max_ts`, exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenRange {
    Latest,
    Before(UnixMs),
    After(UnixMs),
}

chorus_domain::wire_enum! {
    /// What all of one's listens can be sorted by ([`Store::listens_by`]).
    pub enum ListenOrder {
        /// When it was played, the newest first.
        Time = "time",
        Title = "title",
        Artist = "artist",
        Album = "album",
        /// The shortest first.
        Length = "length",
    }
}

/// A key with listens but no link yet, with one of its texts (for the resolver).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlinkedKey {
    /// The oldest listen with the key: where the next page starts ([`Store::unlinked_keys`]).
    pub first: ListenId,
    pub key: MessyKey,
    pub text: ListenText,
}

/// A stored link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredLink {
    pub recording: RecordingId,
    pub method: LinkMethod,
}

/// A library recording's names, for matching a listen's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingNames {
    pub id: RecordingId,
    /// Every alias of the title.
    pub titles: Vec<String>,
    /// The credit as it reads ("Metric feat. Brie Larson").
    pub artist: String,
    /// The primary names of the releases it is on.
    pub releases: Vec<String>,
}

// ───────────────────────────── outbox ─────────────────────────────

/// A listen ready to go to a sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingListen {
    pub id: ListenId,
    pub user: UserId,
    pub at: UnixMs,
    pub text: ListenText,
}

/// A delivery claimed by a worker: the listen and its delivery as it was before this attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimed {
    /// The account it goes to (its protocol is the claiming sink's).
    pub account: ScrobbleAccountId,
    /// The credential's generation when it was claimed ([`WriteTx::credential_changed`]).
    pub generation: u32,
    pub listen: OutgoingListen,
    pub delivery: Delivery,
}

/// The stored columns of a delivery, mapped back in one place.
struct RawDelivery {
    state: String,
    attempts: i64,
    next_at: Option<i64>,
    last_error: Option<String>,
    reason: Option<String>,
    updated_at: i64,
}

impl RawDelivery {
    fn into_delivery(self) -> Result<Delivery> {
        let bad = |c: &'static str, v: &str| corrupt("outbox", c, v);
        let attempts = u32::try_from(self.attempts).map_err(|_| bad("attempts", &self.attempts.to_string()))?;
        let last_error = self
            .last_error
            .as_deref()
            .map(|e| FailureClass::parse(e).ok_or_else(|| bad("last_error", e)))
            .transpose()?;
        Ok(match DeliveryState::parse(&self.state).ok_or_else(|| bad("state", &self.state))? {
            DeliveryState::Pending => Delivery::Pending {
                attempts,
                next_at: UnixMs(self.next_at.ok_or_else(|| bad("next_at", "NULL"))?),
                last_error,
            },
            DeliveryState::Sent => Delivery::Sent { at: UnixMs(self.updated_at) },
            DeliveryState::Failed => Delivery::Failed { attempts, reason: self.reason.unwrap_or_default() },
            DeliveryState::Held => Delivery::Held { attempts },
        })
    }
}

/// The columns a delivery is stored as.
pub(crate) struct DeliveryColumns {
    pub(crate) state: &'static str,
    pub(crate) attempts: i64,
    pub(crate) next_at: Option<i64>,
    pub(crate) last_error: Option<&'static str>,
    pub(crate) reason: Option<String>,
}

pub(crate) fn delivery_columns(d: &Delivery) -> DeliveryColumns {
    let (attempts, next_at, last_error, reason) = match d {
        Delivery::Pending { attempts, next_at, last_error } => {
            (*attempts, Some(next_at.0), last_error.map(FailureClass::as_str), None)
        }
        Delivery::Sent { .. } => (0, None, None, None),
        Delivery::Failed { attempts, reason } => (*attempts, None, None, Some(reason.clone())),
        Delivery::Held { attempts } => (*attempts, None, Some(FailureClass::Auth.as_str()), None),
    };
    DeliveryColumns { state: d.state().as_str(), attempts: i64::from(attempts), next_at, last_error, reason }
}

impl Store {
    /// A library track as a listen's text: title, credit, album, album artist, number, length,
    /// MBIDs and ISRC from the index.
    pub async fn track_listen_facts(&self, track: TrackId) -> Result<Option<TrackListenFacts>> {
        let raw = track.raw();
        let r = sqlx::query!(
            r#"SELECT t.recording_id AS "recording!: i64", t.position AS number, rec.duration_ms, rec.mbid AS recording_mbid,
                      rel.mbid AS release_mbid, rec.isrc,
                      t.title AS "title!: String", ra.text AS "album!: String",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = t.credit_id) AS "artist: String",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = rel.credit_id) AS "album_artist: String"
               FROM track t
               JOIN recording rec ON rec.id = t.recording_id
               JOIN release rel ON rel.id = t.release_id
               JOIN release_alias ra ON ra.release_id = rel.id AND ra.is_primary = 1
               WHERE t.id = ?"#,
            raw
        )
        .fetch_optional(self.reader())
        .await?;
        let Some(r) = r else { return Ok(None) };
        let text = RawText {
            artist: fitting(&r.artist.unwrap_or_default()),
            title: fitting(&r.title),
            release: Some(fitting(&r.album)),
            release_artist: r.album_artist,
            track_number: r.number,
            duration_ms: r.duration_ms,
            recording_mbid: r.recording_mbid,
            release_mbid: r.release_mbid,
            artist_mbids: "[]".to_owned(),
            isrc: r.isrc,
            client: None,
        }
        .into_text("track")?;
        Ok(Some(TrackListenFacts { track, recording: Id::from_raw(r.recording), text }))
    }

    /// How these listens stand with their user's scrobble accounts.
    pub async fn listen_deliveries(&self, listens: &[ListenId]) -> Result<Vec<ListenDelivery>> {
        let ids = serde_json::to_string(&listens.iter().map(|l| l.raw()).collect::<Vec<_>>())
            .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let rows = sqlx::query!(
            r#"SELECT o.listen_id AS "listen_id!: i64", a.protocol, o.state, o.attempts, o.next_at, o.reason
               FROM json_each(?) j
               JOIN outbox o ON o.listen_id = j.value
               JOIN scrobble_account a ON a.id = o.account_id
               ORDER BY o.listen_id, o.account_id"#,
            ids
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(ListenDelivery {
                    listen: Id::from_raw(r.listen_id),
                    protocol: Sink::parse(&r.protocol)
                        .ok_or_else(|| corrupt("scrobble_account", "protocol", &r.protocol))?,
                    state: DeliveryState::parse(&r.state).ok_or_else(|| corrupt("outbox", "state", &r.state))?,
                    attempts: u32::try_from(r.attempts).unwrap_or(0),
                    next_at: r.next_at.map(UnixMs),
                    reason: r.reason,
                })
            })
            .collect()
    }

    /// A user's listens, newest first (ListenBrainz `GET /1/user/{u}/listens`).
    pub async fn recent_listens(&self, user: UserId, range: ListenRange, count: u32) -> Result<Vec<StoredListen>> {
        let (min, max) = match range {
            ListenRange::Latest => (i64::MIN, i64::MAX),
            ListenRange::Before(t) => (i64::MIN, t.0),
            ListenRange::After(t) => (t.0, i64::MAX),
        };
        let (u, count) = (user.raw(), i64::from(count));
        let ids = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM listen WHERE user_id = ?1 AND listened_at > ?2 AND listened_at < ?3
               ORDER BY listened_at DESC, id DESC LIMIT ?4"#,
            u,
            min,
            max,
            count
        )
        .fetch_all(self.reader())
        .await?;
        self.listen_rows(&ids).await
    }

    /// One page of all the user's listens in another order than time [G-399]. Those without the value
    /// come last whichever way it is turned; equals the newest first.
    pub async fn listens_by(
        &self,
        user: UserId,
        (order, reversed): (ListenOrder, bool),
        offset: u32,
        count: u32,
    ) -> Result<Vec<StoredListen>> {
        let (user, order, offset, count) = (user.raw(), order.as_str(), i64::from(offset), i64::from(count));
        let ids = sqlx::query_scalar!(
            r#"WITH keyed AS MATERIALIZED (
                   SELECT l.id, l.listened_at AS at,
                          CASE ?2 WHEN 'title' THEN l.title WHEN 'artist' THEN l.artist WHEN 'album' THEN l.release
                                  WHEN 'length' THEN ifnull(l.duration_ms, c.duration_ms) ELSE -l.listened_at END AS k
                   FROM listen l
                   LEFT JOIN listen_link n ON n.user_id = l.user_id AND n.messy_key = l.messy_key
                   LEFT JOIN recording c ON c.id = n.recording_id
                   WHERE l.user_id = ?1)
               SELECT id AS "id!: i64" FROM keyed
               ORDER BY k IS NULL, CASE WHEN NOT ?3 THEN k END COLLATE NOCASE, CASE WHEN ?3 THEN k END COLLATE NOCASE DESC,
                        at DESC, id DESC LIMIT ?4 OFFSET ?5"#,
            user,
            order,
            reversed,
            count,
            offset
        )
        .fetch_all(self.reader())
        .await?;
        self.listen_rows(&ids).await
    }

    /// These listens, in the order given.
    pub(crate) async fn listen_rows(&self, ids: &[i64]) -> Result<Vec<StoredListen>> {
        let ids = crate::browse::id_list(ids)?;
        let rows = sqlx::query!(
            r#"SELECT l.id AS "id!: i64", l.uuid, l.listened_at, l.created_at, l.messy_key, l.artist, l.title, l.release, l.release_artist,
                      l.track_number, l.duration_ms, l.recording_mbid, l.release_mbid, l.artist_mbids, l.isrc, l.client,
                      l.origin, l.device_id, l.import_source, l.page, l.service, k.recording_id,
                      d.name AS "device?: String", p.ended AS "ended?: String", p.heard_ms AS "heard_ms?: i64"
               FROM json_each(?1) j JOIN listen l ON l.id = j.value
               LEFT JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               LEFT JOIN device d ON d.id = l.device_id
               LEFT JOIN play p ON p.id = l.play_id
               ORDER BY j.key"#,
            ids
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let kind = OriginKind::parse(&r.origin).ok_or_else(|| corrupt("listen", "origin", &r.origin))?;
                let source = r
                    .import_source
                    .as_deref()
                    .map(|s| ImportSource::parse(s).ok_or_else(|| corrupt("listen", "import_source", s)))
                    .transpose()?;
                let origin = ListenOrigin::from_parts(kind, r.device_id.map(Id::from_raw), source)
                    .ok_or_else(|| corrupt("listen", "origin", format!("{} without its device or source", r.origin)))?;
                let key =
                    MessyKey::from_stored(&r.messy_key).ok_or_else(|| corrupt("listen", "messy_key", &r.messy_key))?;
                let play = r.heard_ms.map(|heard| {
                    let ended = r.ended.as_deref();
                    let ended = ended.map(|e| EndReason::parse(e).ok_or_else(|| corrupt("play", "ended", e)));
                    Ok::<_, StoreError>(StoredPlay {
                        ended: ended.transpose()?,
                        heard: DurationMs(u64::try_from(heard).unwrap_or(0)),
                    })
                });
                let mut text = raw_text!(r).into_text("listen")?;
                (text.page, text.service) = (r.page, r.service);
                Ok(StoredListen {
                    id: Id::from_raw(r.id),
                    uid: Uid::parse(&r.uuid).map_err(|_| corrupt("listen", "uuid", &r.uuid))?,
                    at: UnixMs(r.listened_at),
                    inserted_at: UnixMs(r.created_at),
                    key,
                    text,
                    origin,
                    recording: r.recording_id.map(Id::from_raw),
                    device: r.device,
                    play: play.transpose()?,
                })
            })
            .collect()
    }

    /// The link of a key, if any.
    pub async fn link_of(&self, user: UserId, key: &MessyKey) -> Result<Option<StoredLink>> {
        let (u, k) = (user.raw(), key.as_str());
        let r = sqlx::query!(
            r#"SELECT recording_id AS "recording!: i64", method FROM listen_link WHERE user_id = ? AND messy_key = ?"#,
            u,
            k
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| {
            let method = LinkMethod::parse(&r.method).ok_or_else(|| corrupt("listen_link", "method", &r.method))?;
            Ok(StoredLink { recording: Id::from_raw(r.recording), method })
        })
        .transpose()
    }

    /// Keys with listens and no link, oldest listen first, one text each; keys a person keeps
    /// unlinked (`listen_link_block`) are left out: they are not the resolver's to link. `after`: the
    /// [`UnlinkedKey::first`] of the page before.
    pub async fn unlinked_keys(&self, user: UserId, after: Option<ListenId>, limit: u32) -> Result<Vec<UnlinkedKey>> {
        let (u, after, limit) = (user.raw(), after.map_or(0, Id::raw), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT l.id AS "id!: i64", l.messy_key, l.artist, l.title, l.release, l.release_artist, l.track_number,
                      l.duration_ms, l.recording_mbid, l.release_mbid, l.artist_mbids, l.isrc, l.client
               FROM listen l
               WHERE l.id > ?3 AND l.id IN (SELECT MIN(l2.id) FROM listen l2 WHERE l2.user_id = ?1
                                AND NOT EXISTS (SELECT 1 FROM listen_link k WHERE k.user_id = l2.user_id AND k.messy_key = l2.messy_key)
                                AND NOT EXISTS (SELECT 1 FROM listen_link_block b WHERE b.user_id = l2.user_id AND b.messy_key = l2.messy_key)
                              GROUP BY l2.messy_key)
               ORDER BY l.id LIMIT ?2"#,
            u,
            limit,
            after
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let key =
                    MessyKey::from_stored(&r.messy_key).ok_or_else(|| corrupt("listen", "messy_key", &r.messy_key))?;
                let text = raw_text!(r).into_text("listen")?;
                Ok(UnlinkedKey { first: Id::from_raw(r.id), key, text })
            })
            .collect()
    }

    /// One stored text of `user`'s listens with this key (a ListenBrainz MSID names a key).
    pub async fn text_of_key(&self, user: UserId, key: &MessyKey) -> Result<Option<ListenText>> {
        let (u, k) = (user.raw(), key.as_str());
        let r = sqlx::query!(
            r#"SELECT artist, title, release, release_artist, track_number, duration_ms, recording_mbid, release_mbid,
                      artist_mbids, isrc, client
               FROM listen WHERE user_id = ? AND messy_key = ? ORDER BY id DESC LIMIT 1"#,
            u,
            k
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| raw_text!(r).into_text("listen")).transpose()
    }

    /// `user`'s listen with this key that started within the second `at_s` (ListenBrainz names a
    /// listen by `listened_at` in seconds and its MSID).
    pub async fn listen_at_second(&self, user: UserId, at_s: i64, key: &MessyKey) -> Result<Option<ListenId>> {
        let (u, k) = (user.raw(), key.as_str());
        let (from, to) = (at_s.saturating_mul(1000), at_s.saturating_mul(1000).saturating_add(999));
        let id = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM listen WHERE user_id = ? AND messy_key = ? AND listened_at BETWEEN ? AND ?
               ORDER BY id LIMIT 1"#,
            u,
            k,
            from,
            to
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(id.map(Id::from_raw))
    }

    /// The library recording with this MBID: any of its MBIDs (`external_id`, so the MBIDs of
    /// recordings merged into it count too).
    pub async fn recording_by_mbid(&self, mbid: Mbid<Recording>) -> Result<Option<RecordingId>> {
        let s = mbid.to_string();
        let id = sqlx::query_scalar!(
            r#"SELECT recording_id AS "id!: i64" FROM external_id
               WHERE namespace = 'mb' AND value = ? AND recording_id IS NOT NULL ORDER BY recording_id LIMIT 1"#,
            s
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(id.map(Id::from_raw))
    }

    /// Library recordings with this ISRC (at most a few): any of a recording's ISRCs, not only
    /// its first (research/09 A4: ISRCs are many-to-many).
    pub async fn recordings_by_isrc(&self, isrc: &Isrc) -> Result<Vec<RecordingId>> {
        let s = isrc.as_str();
        let ids = sqlx::query_scalar!(
            r#"SELECT DISTINCT recording_id AS "id!: i64" FROM external_id
               WHERE namespace = 'isrc' AND value = ? AND recording_id IS NOT NULL ORDER BY 1 LIMIT 8"#,
            s
        )
        .fetch_all(self.reader())
        .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }

    /// A library recording's length, if known (deciding imported plays).
    pub async fn recording_duration(&self, recording: RecordingId) -> Result<Option<DurationMs>> {
        let r = recording.raw();
        let d = sqlx::query_scalar!("SELECT duration_ms FROM recording WHERE id = ?", r)
            .fetch_optional(self.reader())
            .await?
            .flatten();
        Ok(duration(d))
    }

    /// Users with at least one listen (the resolver's sweep after a scan).
    pub async fn users_with_listens(&self) -> Result<Vec<UserId>> {
        let ids = sqlx::query_scalar!(r#"SELECT DISTINCT user_id AS "u!: i64" FROM listen ORDER BY user_id"#)
            .fetch_all(self.reader())
            .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }

    /// A delivery's current state.
    pub async fn delivery(&self, listen: ListenId, account: ScrobbleAccountId) -> Result<Option<Delivery>> {
        let (l, a) = (listen.raw(), account.raw());
        let r = sqlx::query_as!(
            RawDelivery,
            r#"SELECT state, attempts, next_at, last_error, reason, updated_at FROM outbox WHERE listen_id = ? AND account_id = ?"#,
            l,
            a
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawDelivery::into_delivery).transpose()
    }

    /// Deliveries per state to every account speaking `sink` (tests, a quick overview).
    pub async fn outbox_counts(&self, sink: Sink) -> Result<Vec<(DeliveryState, u64)>> {
        let s = sink.as_str();
        let rows = sqlx::query!(
            r#"SELECT o.state, COUNT(*) AS "n!: i64" FROM outbox o JOIN scrobble_account a ON a.id = o.account_id
               WHERE a.protocol = ? GROUP BY o.state ORDER BY o.state"#,
            s
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let st = DeliveryState::parse(&r.state).ok_or_else(|| corrupt("outbox", "state", &r.state))?;
                Ok((st, u64::try_from(r.n).unwrap_or(0)))
            })
            .collect()
    }
}

impl WriteTx {
    /// Store a play's new events (resent ones are ignored), judge the whole play again, and
    /// cache the verdict on the play. The caller makes the listens the verdict adds
    /// (`listens - emitted`) and then calls [`Self::add_listens_emitted`].
    pub async fn append_play_events(
        &mut self,
        h: &PlayHeader,
        events: &[PlayEvent],
    ) -> Result<std::result::Result<PlayProgress, PlayRefusal>> {
        if events.iter().any(|e| e.play != h.play || e.device != h.device) {
            return Ok(Err(PlayRefusal::MixedPlays));
        }
        let id = h.play.uuid().hyphenated().to_string();
        let (user, device, track) = (h.user.raw(), h.device.raw(), h.track.raw());
        let recording = sqlx::query_scalar!(r#"SELECT recording_id AS "r!: i64" FROM track WHERE id = ?"#, track)
            .fetch_optional(self.conn())
            .await?;
        let existing = sqlx::query!(
            r#"SELECT user_id, device_id, recording_id, duration_ms, listens_emitted FROM play WHERE id = ?"#,
            id
        )
        .fetch_optional(self.conn())
        .await?;
        let (emitted, recording_now, len) = match existing {
            Some(p) if p.user_id != user || p.device_id != device => return Ok(Err(PlayRefusal::OtherDevice)),
            // A play is one song: another edition of the same recording is the same play.
            Some(p) if p.recording_id.is_some() && p.recording_id != recording => {
                return Ok(Err(PlayRefusal::OtherTrack));
            }
            Some(p) => (
                u32::try_from(p.listens_emitted).unwrap_or(u32::MAX),
                p.recording_id.map(Id::from_raw),
                duration(p.duration_ms),
            ),
            None => {
                let (now, len) = (self.now().0, h.duration.map(ms));
                let first = events.iter().map(|e| e.at.0).min().unwrap_or(now);
                let copy = crate::browse::served_copy(self.conn(), h.track, Some(h.user), Network::Any).await?;
                sqlx::query!(
                    "INSERT INTO play (id, user_id, device_id, copy_id, recording_id, duration_ms, started_at, updated_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    id,
                    user,
                    device,
                    copy,
                    recording,
                    len,
                    first,
                    now
                )
                .execute(self.conn())
                .await?;
                (0, recording.map(Id::from_raw), h.duration)
            }
        };
        let mut new_events = 0;
        for e in events {
            let c = columns(e.kind);
            let seq = i64::from(e.seq.0);
            let at = e.at.0;
            let done = sqlx::query!(
                "INSERT OR IGNORE INTO play_event (play_id, seq, at, kind, position_ms, to_ms, reason) VALUES (?, ?, ?, ?, ?, ?, ?)",
                id,
                seq,
                at,
                c.kind,
                c.position,
                c.to,
                c.reason
            )
            .execute(self.conn())
            .await?;
            new_events += u32::try_from(done.rows_affected()).unwrap_or(0);
        }
        let all = self.play_events(h.play, h.device).await?;
        if all.len() > MAX_EVENTS_PER_PLAY {
            return Ok(Err(PlayRefusal::TooManyEvents));
        }
        let verdict = judge(&all, len);
        let heard = i64::try_from(verdict.heard.get()).unwrap_or(i64::MAX);
        let ended = verdict.ended.map(EndReason::as_str);
        let started = verdict.started_at.map(|t| t.0);
        let now = self.now().0;
        sqlx::query!(
            "UPDATE play SET heard_ms = ?, ended = ?, started_at = COALESCE(?, started_at), updated_at = ? WHERE id = ?",
            heard,
            ended,
            started,
            now,
            id
        )
        .execute(self.conn())
        .await?;
        let others = self.handed_over(h, recording_now, &all).await?;
        let mut heard = verdict.heard;
        let (mut emitted, mut since) = (emitted, verdict.started_at);
        for (events, made) in &others {
            let v = judge(events, len);
            heard = heard.plus(v.heard);
            emitted = emitted.saturating_add(*made);
            since = since.into_iter().chain(v.started_at).min();
        }
        let listens = listens_in(heard, len);
        Ok(Ok(PlayProgress { verdict, listens, emitted, since, new_events, recording: recording_now, duration: len }))
    }

    /// The other plays of the same playthrough, each with its events and the listens it made: the
    /// song moved between devices or tabs, perhaps more than once. Found anew for every batch, so
    /// the order in which devices report doesn't matter.
    async fn handed_over(
        &mut self,
        h: &PlayHeader,
        recording: Option<RecordingId>,
        events: &[PlayEvent],
    ) -> Result<Vec<(Vec<PlayEvent>, u32)>> {
        let (Some(recording), Some(first), Some(last)) = (recording, events.first(), events.last()) else {
            return Ok(Vec::new());
        };
        let (id, user, rec) = (h.play.uuid().hyphenated().to_string(), h.user.raw(), recording.raw());
        let from = first.at.0.saturating_sub(HANDOVER_WITHIN_MS);
        let to = last.at.0.saturating_add(HANDOVER_WITHIN_MS);
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: String", device_id, listens_emitted FROM play
               WHERE recording_id = ? AND user_id = ? AND id <> ? AND started_at BETWEEN ? AND ?
               ORDER BY started_at DESC LIMIT 50"#,
            rec,
            user,
            id,
            from,
            to
        )
        .fetch_all(self.conn())
        .await?;
        let mut rest = Vec::with_capacity(rows.len());
        for r in rows {
            let play = PlayId::parse(&r.id).ok_or_else(|| corrupt("play", "id", &r.id))?;
            let events = self.play_events(play, Id::from_raw(r.device_id)).await?;
            rest.push((events, u32::try_from(r.listens_emitted).unwrap_or(u32::MAX)));
        }
        let mut chain: Vec<(Vec<PlayEvent>, u32)> = Vec::new();
        loop {
            let joins = |e: &[PlayEvent]| {
                let touches = |o: &[PlayEvent]| continues(o, e) || continues(e, o);
                touches(events) || chain.iter().any(|(o, _)| touches(o))
            };
            let (found, left): (Vec<_>, Vec<_>) = rest.into_iter().partition(|(e, _)| joins(e));
            if found.is_empty() {
                return Ok(chain);
            }
            chain.extend(found);
            rest = left;
        }
    }

    /// Every stored event of a play.
    async fn play_events(&mut self, play: PlayId, device: DeviceId) -> Result<Vec<PlayEvent>> {
        let id = play.uuid().hyphenated().to_string();
        let rows = sqlx::query!(
            r#"SELECT seq, at, kind, position_ms, to_ms, reason FROM play_event WHERE play_id = ? ORDER BY seq"#,
            id
        )
        .fetch_all(self.conn())
        .await?;
        rows.into_iter()
            .map(|r| {
                let kind = event_kind(&r.kind, r.position_ms, r.to_ms, r.reason.as_deref())
                    .ok_or_else(|| corrupt("play_event", "kind", &r.kind))?;
                let seq = u32::try_from(r.seq).map_err(|_| corrupt("play_event", "seq", r.seq.to_string()))?;
                Ok(PlayEvent { device, play, seq: EventSeq(seq), at: UnixMs(r.at), kind })
            })
            .collect()
    }

    /// The public page of the stream a play came from; `None` for a file, or a service without one.
    pub async fn page_of_play(&mut self, play: PlayId) -> Result<Option<String>> {
        let id = play.uuid().hyphenated().to_string();
        let r = sqlx::query!(
            r#"SELECT c.provider, c.provider_ref FROM play p JOIN copy c ON c.id = p.copy_id
               WHERE p.id = ? AND c.kind = 'remote'"#,
            id
        )
        .fetch_optional(self.conn())
        .await?;
        let Some(r) = r else { return Ok(None) };
        Ok(crate::browse::stream_of(r.provider, r.provider_ref)?.web_url())
    }

    /// Record that a play has produced `n` more listens.
    pub async fn add_listens_emitted(&mut self, play: PlayId, n: u32) -> Result<()> {
        let id = play.uuid().hyphenated().to_string();
        let n = i64::from(n);
        sqlx::query!("UPDATE play SET listens_emitted = listens_emitted + ? WHERE id = ?", n, id)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Store a listen unless it is a duplicate of one already stored (`same_listen`). A new
    /// listen's key is linked when the submitter named its recording (method `library`) or the
    /// caller `resolved` it; it is appended to the change log, and queued for each enabled sink
    /// when its origin is forwarded. A resolved link also counts for duplicate detection.
    pub async fn insert_listen(
        &mut self,
        l: &NewListen,
        play: Option<PlayId>,
        resolved: Option<&Link>,
    ) -> Result<ListenInsert> {
        let key = l.text.key();
        let recording = match (l.recording, resolved) {
            (Some(r), _) => Some(r),
            (None, Some(link)) => Some(link.found.target),
            (None, None) => self.linked(l.user, &key).await?,
        };
        if self.tombstoned(l, &key).await? {
            return Ok(ListenInsert::Tombstoned);
        }
        if let Some(dup) = self.find_duplicate(l, &key, recording).await? {
            return Ok(ListenInsert::Duplicate(dup));
        }
        let t = &l.text;
        let (user, at, k) = (l.user.raw(), l.at.0, key.as_str());
        let (artist, title, release) = (t.artist(), t.title(), t.release());
        let number = t.track_number.map(i64::from);
        let len = t.duration.filter(|d| *d <= LONGEST_SONG).map(ms);
        let recording_mbid = t.recording_mbid.map(|m| m.to_string());
        let release_mbid = t.release_mbid.map(|m| m.to_string());
        let artist_mbids = serde_json::to_string(&t.artist_mbids.iter().map(ToString::to_string).collect::<Vec<_>>())
            .map_err(|e| StoreError::Db(sqlx::Error::Encode(Box::new(e))))?;
        let isrc = t.isrc.as_ref().map(Isrc::as_str);
        let origin = l.origin.kind().as_str();
        let device = l.origin.device().map(Id::raw);
        let source = l.origin.import_source().map(ImportSource::as_str);
        let play = play.map(|p| p.uuid().hyphenated().to_string());
        let (now, uuid) = (self.now().0, crate::library::public_id());
        // SQLite hands the highest id out again once its row is deleted. A listen's id is never reused:
        // a late answer about the deleted one would mark the new one sent, and its delete job
        // (`listen:<id>`) would be replaced by the new one's.
        let id = sqlx::query_scalar!(
            r#"INSERT INTO listen (id, uuid, user_id, listened_at, messy_key, artist, title, release, release_artist,
                                   track_number, duration_ms, recording_mbid, release_mbid, artist_mbids, isrc, client,
                                   origin, device_id, import_source, play_id, created_at, page, service)
               VALUES (1 + max(ifnull((SELECT max(id) FROM listen), 0),
                               ifnull((SELECT max(id) FROM retired_uid WHERE entity = 'listen'), 0)),
                       ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            user,
            at,
            k,
            artist,
            title,
            release,
            t.release_artist,
            number,
            len,
            recording_mbid,
            release_mbid,
            artist_mbids,
            isrc,
            t.client,
            origin,
            device,
            source,
            play,
            now,
            t.page,
            t.service
        )
        .fetch_one(self.conn())
        .await?;
        let id: ListenId = Id::from_raw(id);
        self.record(Change::Listen { user: l.user, id, op: Op::Upsert });
        if let Some(r) = l.recording {
            let why = format!("played from the library as “{} – {}”", t.artist(), t.title());
            let link =
                Link::new(r, LinkMethod::Library, why).map_err(|e| corrupt("listen_link", "why", e.to_string()))?;
            self.link_key(l.user, &key, &link).await?;
        } else if let Some(link) = resolved {
            self.link_key(l.user, &key, link).await?;
        }
        if l.origin.forwarded() {
            self.enqueue(id, l.user).await?;
        }
        Ok(ListenInsert::Inserted(id))
    }

    pub(crate) async fn linked(&mut self, user: UserId, key: &MessyKey) -> Result<Option<RecordingId>> {
        let (u, k) = (user.raw(), key.as_str());
        let r = sqlx::query_scalar!(
            r#"SELECT recording_id AS "r!: i64" FROM listen_link WHERE user_id = ? AND messy_key = ?"#,
            u,
            k
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(r.map(Id::from_raw))
    }

    /// An already stored listen that is the same play as `l`: every listen of the user within
    /// [`DEDUP_HORIZON_MS`], compared by `same_listen` (keys, title keys and links are compared in
    /// Rust, so a listen without an album still meets its twin with one).
    /// Whether `l` is a listen this user deleted (`chorus_domain::listen::buried`).
    async fn tombstoned(&mut self, l: &NewListen, key: &MessyKey) -> Result<bool> {
        let window = chorus_domain::listen::SAME_LISTEN_WINDOW_MS;
        let (user, from, to) = (l.user.raw(), l.at.0.saturating_sub(window), l.at.0.saturating_add(window));
        let rows = sqlx::query!(
            "SELECT listened_at, messy_key, title_key FROM listen_tombstone
             WHERE user_id = ? AND listened_at BETWEEN ? AND ?",
            user,
            from,
            to
        )
        .fetch_all(self.conn())
        .await?;
        let title_key = l.text.title_key();
        let new = ListenFacts {
            at: l.at,
            key,
            title_key: &title_key,
            recording: None,
            origin: l.origin,
            duration: l.text.duration,
        };
        for r in rows {
            let bad = |k: &str| corrupt("listen_tombstone", "key", k);
            let k = MessyKey::from_stored(&r.messy_key).ok_or_else(|| bad(&r.messy_key))?;
            let t = MessyKey::from_stored(&r.title_key).ok_or_else(|| bad(&r.title_key))?;
            let tomb = chorus_domain::listen::Tombstone { at: UnixMs(r.listened_at), key: &k, title_key: &t };
            if chorus_domain::listen::buried(&tomb, &new) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn find_duplicate(
        &mut self,
        l: &NewListen,
        key: &MessyKey,
        recording: Option<RecordingId>,
    ) -> Result<Option<ListenId>> {
        let user = l.user.raw();
        let (from, to) = (l.at.0.saturating_sub(DEDUP_HORIZON_MS), l.at.0.saturating_add(DEDUP_HORIZON_MS));
        let rows = sqlx::query!(
            r#"SELECT l.id AS "id!: i64", l.listened_at, l.messy_key, l.artist, l.title, l.origin, l.device_id,
                      l.import_source, l.duration_ms, k.recording_id
               FROM listen l
               LEFT JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               WHERE l.user_id = ?1 AND l.listened_at BETWEEN ?2 AND ?3
               ORDER BY abs(l.listened_at - ?4) LIMIT 1000"#,
            user,
            from,
            to,
            l.at.0
        )
        .fetch_all(self.conn())
        .await?;
        let title_key = l.text.title_key();
        let new = ListenFacts {
            at: l.at,
            key,
            title_key: &title_key,
            recording,
            origin: l.origin,
            duration: l.text.duration,
        };
        for r in rows {
            let other_key =
                MessyKey::from_stored(&r.messy_key).ok_or_else(|| corrupt("listen", "messy_key", &r.messy_key))?;
            let other_title = MessyKey::of(&r.artist, &r.title, None);
            let kind = OriginKind::parse(&r.origin).ok_or_else(|| corrupt("listen", "origin", &r.origin))?;
            let source = r.import_source.as_deref().and_then(ImportSource::parse);
            let origin = ListenOrigin::from_parts(kind, r.device_id.map(Id::from_raw), source)
                .ok_or_else(|| corrupt("listen", "origin", &r.origin))?;
            let old = ListenFacts {
                at: UnixMs(r.listened_at),
                key: &other_key,
                title_key: &other_title,
                recording: r.recording_id.map(Id::from_raw),
                origin,
                duration: duration(r.duration_ms),
            };
            if same_listen(&new, &old) {
                return Ok(Some(Id::from_raw(r.id)));
            }
        }
        Ok(None)
    }

    /// Link `key` to a recording for `user`, unless the existing link is stronger or a person's
    /// (`LinkMethod::may_replace`), or a person keeps the key unlinked and this is a guess
    /// (`LinkMethod::respects_block`; a manual link lifts the block). Every listen with the key
    /// follows; each is logged as changed. Returns whether the link changed.
    pub async fn link_key(&mut self, user: UserId, key: &MessyKey, link: &Link) -> Result<bool> {
        let (u, k) = (user.raw(), key.as_str());
        let old = sqlx::query!(
            r#"SELECT recording_id AS "recording!: i64", method FROM listen_link WHERE user_id = ? AND messy_key = ?"#,
            u,
            k
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(old) = old {
            let method = LinkMethod::parse(&old.method).ok_or_else(|| corrupt("listen_link", "method", &old.method))?;
            let same = old.recording == link.found.target.raw() && method == link.method;
            if same || !link.method.may_replace(method) {
                return Ok(false);
            }
        }
        if link.method.respects_block() && self.kept_unlinked(user, key).await? {
            return Ok(false);
        }
        if link.method == LinkMethod::Manual {
            sqlx::query!("DELETE FROM listen_link_block WHERE user_id = ? AND messy_key = ?", u, k)
                .execute(self.conn())
                .await?;
        }
        let rec = link.found.target.raw();
        let (method, confidence, why, now) =
            (link.method.as_str(), link.found.confidence.get(), link.found.why.text(), self.now().0);
        sqlx::query!(
            r#"INSERT INTO listen_link (user_id, messy_key, recording_id, method, confidence, why, linked_at)
               VALUES (?, ?, ?, ?, ?, ?, ?)
               ON CONFLICT (user_id, messy_key) DO UPDATE SET recording_id = excluded.recording_id, method = excluded.method,
                   confidence = excluded.confidence, why = excluded.why, linked_at = excluded.linked_at"#,
            u,
            k,
            rec,
            method,
            confidence,
            why,
            now
        )
        .execute(self.conn())
        .await?;
        let ids =
            sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM listen WHERE user_id = ? AND messy_key = ?"#, u, k)
                .fetch_all(self.conn())
                .await?;
        for id in ids {
            self.record(Change::Listen { user, id: Id::from_raw(id), op: Op::Upsert });
        }
        self.link_likes_by_key(user, key, link.found.target).await?;
        Ok(true)
    }

    /// Queue a new listen for every account the user has enabled.
    async fn enqueue(&mut self, listen: ListenId, user: UserId) -> Result<()> {
        let (l, u, now) = (listen.raw(), user.raw(), self.now().0);
        sqlx::query!(
            r#"INSERT OR IGNORE INTO outbox (listen_id, account_id, state, attempts, next_at, updated_at)
               SELECT ?1, id, 'pending', 0, ?3, ?3 FROM scrobble_account WHERE user_id = ?2 AND enabled = 1"#,
            l,
            u,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Queue a listen that came from an import for every account the user has enabled, except the
    /// service it was exported from, and those that have it. A listen heard live is left alone: it
    /// was queued when it was stored.
    pub async fn forward_import(&mut self, listen: ListenId) -> Result<()> {
        let (l, now) = (listen.raw(), self.now().0);
        let (lb, lastfm) = (Sink::ListenBrainz.default_url(), Sink::LastFm.default_url());
        let (lb, lastfm) = (lb.as_str(), lastfm.as_str());
        // The two protocols' names are also their home services' import sources.
        sqlx::query!(
            r#"INSERT OR IGNORE INTO outbox (listen_id, account_id, state, attempts, next_at, updated_at)
               SELECT l.id, a.id, 'pending', 0, ?2, ?2 FROM listen l JOIN scrobble_account a ON a.user_id = l.user_id
               WHERE l.id = ?1 AND l.import_source IS NOT NULL AND a.enabled = 1
                 AND NOT (a.protocol = l.import_source AND a.base_url IN (?3, ?4))
                 AND NOT EXISTS (SELECT 1 FROM sink_ack k WHERE k.listen_id = l.id AND k.account_id = a.id)"#,
            l,
            now,
            lb,
            lastfm
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Claim up to `limit` deliveries to accounts speaking `sink` that are due at `now`, oldest
    /// listen first, and push their `next_at` out by `lease_ms`, so a worker that dies mid-send
    /// leaves them to be retried after the lease. A listen the account has acknowledged is never
    /// claimed, nor one for a switched-off account (it waits, pending, until it is on again).
    pub async fn claim_due(&mut self, sink: Sink, now: UnixMs, limit: u32, lease_ms: i64) -> Result<Vec<Claimed>> {
        let (s, t, lim) = (sink.as_str(), now.0, i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT o.listen_id AS "id!: i64", o.account_id, o.state, o.attempts, o.next_at, o.last_error, o.reason,
                      o.updated_at, l.user_id, l.listened_at, l.artist, l.title, l.release, l.release_artist, l.track_number,
                      l.duration_ms, l.recording_mbid, l.release_mbid, l.artist_mbids, l.isrc, l.client, l.page, l.service, a.generation
               FROM outbox o JOIN listen l ON l.id = o.listen_id JOIN scrobble_account a ON a.id = o.account_id
               WHERE a.protocol = ?1 AND a.enabled = 1 AND o.state = 'pending' AND o.next_at <= ?2
                 AND NOT EXISTS (SELECT 1 FROM sink_ack k WHERE k.listen_id = o.listen_id AND k.account_id = o.account_id)
               ORDER BY l.listened_at, l.id LIMIT ?3"#,
            s,
            t,
            lim
        )
        .fetch_all(self.conn())
        .await?;
        let lease = t.saturating_add(lease_ms);
        let claimed = crate::browse::json_list(&rows.iter().map(|r| (r.id, r.account_id)).collect::<Vec<_>>())?;
        sqlx::query!(
            "UPDATE outbox SET next_at = ? WHERE (listen_id, account_id) IN
               (SELECT value ->> 0, value ->> 1 FROM json_each(?))",
            lease,
            claimed
        )
        .execute(self.conn())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let delivery = RawDelivery {
                state: r.state,
                attempts: r.attempts,
                next_at: r.next_at,
                last_error: r.last_error,
                reason: r.reason,
                updated_at: r.updated_at,
            }
            .into_delivery()?;
            let mut text = raw_text!(r).into_text("listen")?;
            (text.page, text.service) = (r.page, r.service);
            let listen = OutgoingListen {
                id: Id::from_raw(r.id),
                user: Id::from_raw(r.user_id),
                at: UnixMs(r.listened_at),
                text,
            };
            let generation = generation(r.generation)?;
            out.push(Claimed { account: Id::from_raw(r.account_id), generation, listen, delivery });
        }
        Ok(out)
    }

    /// Store a delivery's new state. A delivery already sent is never changed (returns false), and
    /// becoming sent stores the acknowledgement in the same transaction.
    pub async fn settle(
        &mut self,
        listen: ListenId,
        account: ScrobbleAccountId,
        d: &Delivery,
        note: Option<&str>,
    ) -> Result<bool> {
        let (l, a, now) = (listen.raw(), account.raw(), self.now().0);
        let c = delivery_columns(d);
        let done = sqlx::query!(
            r#"UPDATE outbox SET state = ?, attempts = ?, next_at = ?, last_error = ?, reason = ?, updated_at = ?
               WHERE listen_id = ? AND account_id = ? AND state <> 'sent'"#,
            c.state,
            c.attempts,
            c.next_at,
            c.last_error,
            c.reason,
            now,
            l,
            a
        )
        .execute(self.conn())
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        if let Delivery::Sent { at } = d {
            sqlx::query!(
                "INSERT OR IGNORE INTO sink_ack (listen_id, account_id, acked_at, note) VALUES (?, ?, ?, ?)",
                l,
                a,
                at.0,
                note
            )
            .execute(self.conn())
            .await?;
        }
        Ok(true)
    }

    /// The account's credentials were fixed: every held delivery is due again now.
    pub async fn release_held(&mut self, account: ScrobbleAccountId) -> Result<u64> {
        let (a, now) = (account.raw(), self.now().0);
        let done = sqlx::query!(
            r#"UPDATE outbox SET state = 'pending', next_at = ?1, updated_at = ?1
               WHERE account_id = ?2 AND state = 'held'"#,
            now,
            a
        )
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected() + self.release_held_jobs(account).await?)
    }

    /// Delete one of `user`'s listens. Each account that acknowledged it and can delete
    /// (ListenBrainz protocol) gets a delete job, frozen with what it needs, queued in the same
    /// transaction; the others (Last.fm protocol) are reported as keeping it. Deliveries not yet sent are
    /// dropped with the listen (the cascade). `None` if the user has no such listen.
    pub async fn delete_listen(&mut self, user: UserId, listen: ListenId) -> Result<Option<DeletedListen>> {
        let (u, l) = (user.raw(), listen.raw());
        let row =
            sqlx::query!("SELECT listened_at, messy_key, artist, title FROM listen WHERE id = ? AND user_id = ?", l, u)
                .fetch_optional(self.conn())
                .await?;
        let Some(row) = row else { return Ok(None) };
        // The tombstone (Q15): a client resubmitting this listen later is ignored.
        let title_key = MessyKey::of(&row.artist, &row.title, None);
        let (tk, now) = (title_key.as_str(), self.now().0);
        sqlx::query!(
            "INSERT OR IGNORE INTO listen_tombstone (user_id, listened_at, messy_key, title_key, deleted_at)
             VALUES (?, ?, ?, ?, ?)",
            u,
            row.listened_at,
            row.messy_key,
            tk,
            now
        )
        .execute(self.conn())
        .await?;
        let acks = sqlx::query!(
            r#"SELECT k.account_id, k.acked_at FROM sink_ack k WHERE k.listen_id = ? ORDER BY k.account_id"#,
            l
        )
        .fetch_all(self.conn())
        .await?;
        let mut out = DeletedListen { deleting_at: Vec::new(), kept_at: Vec::new() };
        for a in acks {
            let account = self.account_ref(Id::from_raw(a.account_id)).await?;
            let job = Job::DeleteListen {
                listened_at: UnixMs(row.listened_at),
                artist: row.artist.clone(),
                title: row.title.clone(),
                acked_at: UnixMs(a.acked_at),
            };
            if self.queue_job(&account, &format!("listen:{l}"), &job).await? {
                out.deleting_at.push(account);
            } else {
                out.kept_at.push(account);
            }
        }
        sqlx::query!("DELETE FROM listen WHERE id = ?", l).execute(self.conn()).await?;
        self.record(Change::Listen { user, id: listen, op: Op::Delete });
        Ok(Some(out))
    }
}

/// What deleting a listen did at the services that had it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedListen {
    /// A delete is queued there.
    pub deleting_at: Vec<AccountRef>,
    /// The service can't delete (Last.fm protocol): the listen stays there.
    pub kept_at: Vec<AccountRef>,
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::device::DeviceKind;
    use chorus_domain::outbox::{Outcome, backoff};
    use chorus_domain::retry::RetryClass;

    use super::*;
    use crate::sink::test_support::add_account;
    use crate::testutil::{add_file, file, store};

    struct World {
        store: Store,
        user: UserId,
        phone: DeviceId,
        pano: DeviceId,
        track: TrackId,
        recording: RecordingId,
        _dir: tempfile::TempDir,
    }

    async fn world() -> World {
        let (store, dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let recording = tx.upsert_local_file(&file("Sync/a.opus", "Archangel", 1, Codec::Opus), scan).await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let k = DeviceKind::ChorusApp;
        let phone = tx.create_device(user, "phone", k, k.default_scopes(), false).await.unwrap();
        let k = DeviceKind::Scrobbler;
        let pano = tx.create_device(user, "pano", k, k.default_scopes(), false).await.unwrap();
        tx.commit().await.unwrap();
        let r = recording.raw();
        let track = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM track WHERE recording_id = ?"#, r)
            .fetch_one(store.reader())
            .await
            .unwrap();
        World { store, user, phone, pano, track: Id::from_raw(track), recording, _dir: dir }
    }

    fn listen(w: &World, at: i64, origin: ListenOrigin, title: &str) -> NewListen {
        let mut text = ListenText::new("Burial", title, Some("Untrue")).unwrap();
        text.duration = Some(DurationMs(240_000));
        NewListen { user: w.user, at: UnixMs(at), text, origin, recording: None }
    }

    async fn insert(w: &World, l: &NewListen) -> ListenInsert {
        let mut tx = w.store.write().await.unwrap();
        let r = tx.insert_listen(l, None, None).await.unwrap();
        tx.commit().await.unwrap();
        r
    }

    /// A client sent a length of 292 million years, twice: the sum was more than SQLite counts.
    #[tokio::test]
    async fn an_absurd_length_ends_no_statistics() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        for at in [1_700_000_000_000, 1_700_000_900_000] {
            let mut text = ListenText::new("Burial", &format!("t{at}"), None).unwrap();
            text.duration = Some(DurationMs(u64::MAX / 2));
            let origin = ListenOrigin::External { client: w.pano };
            let l = NewListen { user: w.user, at: UnixMs(at), text, origin, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();
        let all = crate::StatsQuery { since: None, until: UnixMs(1_800_000_000_000), utc_offset_minutes: 0 };
        assert_eq!(w.store.listen_stats(w.user, all).await.unwrap().heard_ms, 0);
        // As kept before lengths were checked.
        let mut tx = w.store.write().await.unwrap();
        sqlx::query("UPDATE listen SET duration_ms = 9223372036854775807").execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(w.store.listen_stats(w.user, all).await.unwrap().listens, 2);
    }

    #[tokio::test]
    async fn a_song_with_a_very_long_artist_line_is_still_a_listen() {
        let (store, _dir) = store().await;
        let mut song = file("Sync/a.opus", "Everybody", 1, Codec::Opus);
        song.tags.artists[0].name = "Somebody & ".repeat(200);
        let (recording, _) = add_file(&store, &song).await;
        let text = store.recording_text(recording).await.unwrap().unwrap();
        assert_eq!((text.title(), text.artist().chars().count() <= MAX_TEXT), ("Everybody", true));
    }

    #[tokio::test]
    async fn the_schema_accepts_every_scrobble_enum_value() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        for (i, src) in ImportSource::ALL.iter().enumerate() {
            let mut l = listen(&w, i64::try_from(i).unwrap() * 1_000_000, ListenOrigin::Imported { source: *src }, "x");
            l.text = ListenText::new("a", &format!("t{i}"), None).unwrap();
            assert!(matches!(tx.insert_listen(&l, None, None).await.unwrap(), ListenInsert::Inserted(_)));
        }
        for o in [ListenOrigin::Played { device: w.phone }, ListenOrigin::External { client: w.pano }] {
            let l = listen(&w, 9_000_000_000 + i64::from(o.kind() == OriginKind::Played) * 10_000_000, o, "y");
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        assert_eq!(OriginKind::ALL.len(), 3);
        for m in LinkMethod::ALL {
            let link = Link::new(w.recording, *m, "test").unwrap();
            let key = MessyKey::of("k", m.as_str(), None);
            sqlx::query!("DELETE FROM listen_link").execute(tx.conn()).await.unwrap();
            assert!(tx.link_key(w.user, &key, &link).await.unwrap());
        }
        let (user, now) = (w.user.raw(), 1_i64);
        let mut accounts = Vec::new();
        for s in Sink::ALL {
            accounts.push(add_account(&mut tx, w.user, *s).await.raw());
        }
        let account = accounts[1];
        let first =
            sqlx::query_scalar!(r#"SELECT MIN(id) AS "id!: i64" FROM listen"#).fetch_one(tx.conn()).await.unwrap();
        for (st, err) in DeliveryState::ALL.iter().zip(FailureClass::ALL.iter().cycle()) {
            let (st, err) = (st.as_str(), err.as_str());
            let next = (st == "pending").then_some(now);
            let reason = (st == "failed").then_some("why");
            sqlx::query!("DELETE FROM outbox").execute(tx.conn()).await.unwrap();
            sqlx::query!(
                "INSERT INTO outbox (listen_id, account_id, state, next_at, last_error, reason, updated_at) VALUES (?, ?, ?, ?, ?, ?, 0)",
                first,
                account,
                st,
                next,
                err,
                reason
            )
            .execute(tx.conn())
            .await
            .unwrap();
        }
        for e in FailureClass::ALL {
            let e = e.as_str();
            sqlx::query!("UPDATE outbox SET last_error = ?", e).execute(tx.conn()).await.unwrap();
        }
        for r in EndReason::ALL {
            let (id, rs) = (format!("{user:036}"), r.as_str());
            sqlx::query!(
                "INSERT OR REPLACE INTO play (id, user_id, device_id, started_at, ended, updated_at) VALUES (?, ?, ?, 0, ?, 0)",
                id,
                user,
                1,
                rs
            )
            .execute(tx.conn())
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();
    }

    fn ev(w: &World, play: PlayId, seq: u32, at: i64, kind: PlayEventKind) -> PlayEvent {
        PlayEvent { device: w.phone, play, seq: EventSeq(seq), at: UnixMs(at), kind }
    }

    #[tokio::test]
    async fn play_events_are_judged_again_and_resends_change_nothing() {
        let w = world().await;
        let play = PlayId::parse("6f1c2b1e-9a51-4d8e-9a43-1f0c7b2e5d10").unwrap();
        let h = PlayHeader { user: w.user, device: w.phone, play, track: w.track, duration: Some(DurationMs(200_000)) };
        let first = [ev(&w, play, 0, 1_000, PlayEventKind::Started { at: Position(0) })];
        let rest = [
            ev(&w, play, 1, 61_000, PlayEventKind::Paused { at: Position(60_000) }),
            ev(&w, play, 2, 90_000, PlayEventKind::Resumed { at: Position(60_000) }),
            ev(&w, play, 3, 140_000, PlayEventKind::Ended { at: Position(110_000), reason: EndReason::Skipped }),
        ];
        let mut tx = w.store.write().await.unwrap();
        let p = tx.append_play_events(&h, &first).await.unwrap().unwrap();
        assert_eq!((p.verdict.listens, p.new_events, p.emitted), (0, 1, 0));
        let p = tx.append_play_events(&h, &[first.as_slice(), &rest].concat()).await.unwrap().unwrap();
        assert_eq!((p.verdict.heard.get(), p.verdict.listens, p.new_events), (110_000, 1, 3));
        assert_eq!(p.verdict.ended, Some(EndReason::Skipped));
        tx.add_listens_emitted(play, 1).await.unwrap();
        let p = tx.append_play_events(&h, &rest).await.unwrap().unwrap();
        assert_eq!((p.new_events, p.emitted, p.recording), (0, 1, Some(w.recording)));
        // The play names the copy heard and its recording.
        let (copy, rec): (Option<i64>, Option<i64>) =
            sqlx::query_as("SELECT copy_id, recording_id FROM play").fetch_one(tx.conn()).await.unwrap();
        let served =
            crate::browse::served_copy(tx.conn(), w.track, None, chorus_domain::copy_rule::Network::Any).await.unwrap();
        assert_eq!((copy, rec), (served, Some(w.recording.raw())));
        assert!(copy.is_some());
        // The same play id from another device, or for another song, is refused.
        let other = PlayHeader { device: w.pano, ..h };
        let pano_ev = [PlayEvent { device: w.pano, ..first[0] }];
        assert_eq!(tx.append_play_events(&other, &pano_ev).await.unwrap(), Err(PlayRefusal::OtherDevice));
        let other = PlayHeader { track: Id::from_raw(999), ..h };
        assert_eq!(tx.append_play_events(&other, &first).await.unwrap(), Err(PlayRefusal::OtherTrack));
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn duplicates_are_refused_within_the_window_and_across_sources() {
        let w = world().await;
        let pano = ListenOrigin::External { client: w.pano };
        let phone = ListenOrigin::External { client: w.phone };
        let a = insert(&w, &listen(&w, 1_000_000, pano, "Archangel")).await;
        assert!(matches!(a, ListenInsert::Inserted(_)));
        // The same source 20 s later: the same listen.
        assert_eq!(
            insert(&w, &listen(&w, 1_020_000, pano, "Archangel!")).await,
            ListenInsert::Duplicate(a.id().unwrap())
        );
        // Another source stamping the end of the play (200 s later): the same listen.
        assert_eq!(
            insert(&w, &listen(&w, 1_200_000, phone, "ARCHANGEL")).await,
            ListenInsert::Duplicate(a.id().unwrap())
        );
        // The same source 200 s later played it again.
        let again = insert(&w, &listen(&w, 1_200_000, pano, "Archangel")).await;
        assert!(matches!(again, ListenInsert::Inserted(_)));
        // Something else at the same moment is its own listen (no Koito-style collapse).
        assert!(matches!(insert(&w, &listen(&w, 1_000_000, pano, "Ghost Hardware")).await, ListenInsert::Inserted(_)));
        let all = w.store.recent_listens(w.user, ListenRange::Latest, 10).await.unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(w.store.recent_listens(w.user, ListenRange::Before(UnixMs(1_200_000)), 10).await.unwrap().len(), 2);
        assert_eq!(w.store.recent_listens(w.user, ListenRange::After(UnixMs(1_000_000)), 10).await.unwrap().len(), 1);
        let by = async |order, reversed, offset| -> Vec<String> {
            let rows = w.store.listens_by(w.user, (order, reversed), offset, 10).await.unwrap();
            rows.iter().map(|l| format!("{} {}", l.text.title(), l.at.0)).collect()
        };
        let (new, old, other) = ("Archangel 1200000", "Archangel 1000000", "Ghost Hardware 1000000");
        assert_eq!(by(ListenOrder::Title, false, 0).await, [new, old, other]);
        assert_eq!(by(ListenOrder::Title, true, 0).await, [other, new, old], "equals stay the newest first");
        assert_eq!(by(ListenOrder::Title, false, 2).await, [other]);
        assert_eq!(by(ListenOrder::Time, false, 0).await[0], new);
        assert_eq!(by(ListenOrder::Time, true, 0).await[2], new);
    }

    #[tokio::test]
    async fn a_link_follows_the_key_and_a_manual_one_wins() {
        let w = world().await;
        let pano = ListenOrigin::External { client: w.pano };
        let a = insert(&w, &listen(&w, 1_000_000, pano, "Archangel")).await;
        insert(&w, &listen(&w, 5_000_000, pano, "Archangel")).await;
        let key = listen(&w, 0, pano, "Archangel").text.key();
        assert_eq!(w.store.unlinked_keys(w.user, None, 10).await.unwrap().len(), 1);
        let seq_before = *w.store.subscribe().borrow();
        let mut tx = w.store.write().await.unwrap();
        let guess = Link::new(w.recording, LinkMethod::LibraryText, "same artist and title").unwrap();
        assert!(tx.link_key(w.user, &key, &guess).await.unwrap());
        assert_eq!(tx.pending_changes(), 2, "both listens with the key are logged as changed");
        let manual = Link::new(Id::from_raw(w.recording.raw()), LinkMethod::Manual, "the owner chose it").unwrap();
        assert!(tx.link_key(w.user, &key, &manual).await.unwrap());
        assert!(!tx.link_key(w.user, &key, &Link::new(w.recording, LinkMethod::Mbid, "mbid").unwrap()).await.unwrap());
        tx.commit().await.unwrap();
        assert!(*w.store.subscribe().borrow() > seq_before);
        let all = w.store.recent_listens(w.user, ListenRange::Latest, 10).await.unwrap();
        assert!(all.iter().all(|l| l.recording == Some(w.recording)));
        assert_eq!(w.store.link_of(w.user, &key).await.unwrap().unwrap().method, LinkMethod::Manual);
        assert_eq!(w.store.unlinked_keys(w.user, None, 10).await.unwrap().len(), 0);
        // A rescan that drops the recording unlinks; the listens and their text stay.
        let r = w.recording.raw();
        let mut tx = w.store.write().await.unwrap();
        sqlx::query!("DELETE FROM recording WHERE id = ?", r).execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        let all = w.store.recent_listens(w.user, ListenRange::Latest, 10).await.unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|l| l.recording.is_none()) && all.iter().any(|l| l.id == a.id().unwrap()));
    }

    #[tokio::test]
    async fn the_outbox_delivers_once_and_never_after_an_acknowledgement() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let lb = add_account(&mut tx, w.user, Sink::ListenBrainz).await;
        tx.commit().await.unwrap();
        let live = insert(&w, &listen(&w, 1_000_000, ListenOrigin::External { client: w.pano }, "Archangel")).await;
        let imported = listen(&w, 9_000_000, ListenOrigin::Imported { source: ImportSource::ListenBrainz }, "Etched");
        insert(&w, &imported).await;
        assert_eq!(w.store.outbox_counts(Sink::LastFm).await.unwrap(), [], "no Last.fm account");

        // Queued at the transaction's wall-clock time, so "now" is a little after it.
        let now = UnixMs(crate::now().0 + 1_000);
        let mut tx = w.store.write().await.unwrap();
        let claimed = tx.claim_due(Sink::ListenBrainz, now, 10, 300_000).await.unwrap();
        assert_eq!(claimed.len(), 1, "imports are never forwarded");
        assert_eq!(claimed[0].listen.id, live.id().unwrap());
        // Claimed: not due again until the lease runs out.
        assert_eq!(tx.claim_due(Sink::ListenBrainz, now, 10, 300_000).await.unwrap().len(), 0);
        let failed = claimed[0]
            .delivery
            .clone()
            .after(Outcome::Refused { class: RetryClass::Transient, reason: "503".into() }, now);
        assert!(tx.settle(live.id().unwrap(), lb, &failed, None).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(w.store.delivery(live.id().unwrap(), lb).await.unwrap(), Some(failed.clone()));

        let later = UnixMs(now.0 + backoff(1));
        let mut tx = w.store.write().await.unwrap();
        let claimed = tx.claim_due(Sink::ListenBrainz, later, 10, 300_000).await.unwrap();
        assert_eq!(claimed[0].delivery, failed);
        let sent = claimed[0].delivery.clone().after(Outcome::Accepted, later);
        assert!(tx.settle(live.id().unwrap(), lb, &sent, Some("ok")).await.unwrap());
        // A late "failed" for the same listen can't un-send it.
        let pending = Delivery::new(later);
        assert!(!tx.settle(live.id().unwrap(), lb, &pending, None).await.unwrap());
        tx.commit().await.unwrap();
        let mut tx = w.store.write().await.unwrap();
        assert_eq!(tx.claim_due(Sink::ListenBrainz, UnixMs(i64::MAX), 10, 1).await.unwrap().len(), 0);
        tx.commit().await.unwrap();
        let counts = w.store.outbox_counts(Sink::ListenBrainz).await.unwrap();
        assert_eq!(counts, vec![(DeliveryState::Sent, 1)]);
    }

    #[tokio::test]
    async fn held_deliveries_wait_for_new_credentials() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let fm = add_account(&mut tx, w.user, Sink::LastFm).await;
        tx.commit().await.unwrap();
        let l = insert(&w, &listen(&w, 1_000_000, ListenOrigin::Played { device: w.phone }, "Archangel")).await;
        let mut tx = w.store.write().await.unwrap();
        let c = tx.claim_due(Sink::LastFm, UnixMs(crate::now().0 + 1_000), 10, 1_000).await.unwrap();
        let held =
            c[0].delivery.clone().after(Outcome::Refused { class: RetryClass::Auth, reason: "9".into() }, UnixMs(2));
        tx.settle(l.id().unwrap(), fm, &held, None).await.unwrap();
        assert_eq!(tx.claim_due(Sink::LastFm, UnixMs(i64::MAX), 10, 1).await.unwrap().len(), 0);
        assert_eq!(tx.release_held(fm).await.unwrap(), 1);
        tx.commit().await.unwrap();
        let d = w.store.delivery(l.id().unwrap(), fm).await.unwrap().unwrap();
        assert!(matches!(d, Delivery::Pending { attempts: 1, last_error: Some(FailureClass::Auth), .. }));
    }

    #[tokio::test]
    async fn a_switched_off_sink_keeps_its_deliveries_waiting() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let fm = add_account(&mut tx, w.user, Sink::LastFm).await;
        tx.commit().await.unwrap();
        let l = insert(&w, &listen(&w, 1_000_000, ListenOrigin::Played { device: w.phone }, "Archangel")).await;
        let mut tx = w.store.write().await.unwrap();
        tx.disable_sink_account(fm).await.unwrap();
        assert_eq!(tx.claim_due(Sink::LastFm, UnixMs(i64::MAX), 10, 1).await.unwrap().len(), 0, "off: not claimed");
        tx.enable_sink_account(fm).await.unwrap();
        let c = tx.claim_due(Sink::LastFm, UnixMs(i64::MAX), 10, 1).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(c.len(), 1, "on again: the waiting delivery goes");
        assert_eq!(c[0].listen.id, l.id().unwrap());
        assert_eq!(w.store.users_with_listens().await.unwrap(), vec![w.user]);
        assert_eq!(w.store.recording_duration(w.recording).await.unwrap(), Some(DurationMs(200_000)));
    }

    #[tokio::test]
    async fn a_library_track_reads_as_listen_text() {
        let w = world().await;
        let f = w.store.track_listen_facts(w.track).await.unwrap().unwrap();
        assert_eq!((f.text.artist(), f.text.title(), f.text.release()), ("Burial", "Archangel", Some("Untrue")));
        assert_eq!(
            (f.recording, f.text.track_number, f.text.duration),
            (w.recording, Some(1), Some(DurationMs(200_000)))
        );
        assert_eq!(f.text.release_artist.as_deref(), Some("Burial"));
    }
}
