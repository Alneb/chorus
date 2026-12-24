//! Where plays came from (docs/design/SCROBBLES.md, "Where a play came from").

use chorus_domain::id::UserId;
use chorus_domain::listen::{EndReason, PlayId};
use chorus_domain::play_origin::{PlayOrigin, RadioSpot};
use chorus_domain::radio::{Known, Went};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// A play as the measurement sees it: whose, where it came from, how it went. Nothing says which song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginPlay {
    pub user: String,
    /// `None`: not known.
    pub origin: Option<PlayOrigin>,
    pub went: Went,
}

#[derive(sqlx::FromRow)]
struct Row {
    name: String,
    origin: Option<String>,
    radio_known: Option<String>,
    radio_place: Option<i64>,
    radio_wander: Option<i64>,
    ended: Option<String>,
    heard_ms: i64,
    duration_ms: Option<i64>,
}

impl WriteTx {
    /// Keep where a play came from. What was kept first stays.
    pub async fn put_play_origin(&mut self, play: PlayId, origin: PlayOrigin) -> Result<()> {
        let spot = match origin {
            PlayOrigin::Radio(spot) => Some(spot),
            _ => None,
        };
        sqlx::query(
            "UPDATE play SET origin = ?, radio_known = ?, radio_place = ?, radio_wander = ?
              WHERE id = ? AND origin IS NULL",
        )
        .bind(origin.as_str())
        .bind(spot.map(|s| s.known.as_str()))
        .bind(spot.map(|s| s.place))
        .bind(spot.map(|s| s.wander))
        .bind(play.uuid().hyphenated().to_string())
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// Whether events of this play came before.
    pub async fn has_play(&self, play: PlayId) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM play WHERE id = ?)")
            .bind(play.uuid().hyphenated().to_string())
            .fetch_one(self.reader())
            .await?)
    }

    /// The plays that began since `since`: one user's, or everybody's.
    pub async fn play_origins(&self, user: Option<UserId>, since: UnixMs) -> Result<Vec<OriginPlay>> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT u.name, p.origin, p.radio_known, p.radio_place, p.radio_wander, p.ended, p.heard_ms, p.duration_ms
               FROM play p JOIN user u ON u.id = p.user_id
              WHERE p.started_at >= ?1 AND (?2 IS NULL OR p.user_id = ?2)
              ORDER BY u.name, p.started_at",
        )
        .bind(since.0)
        .bind(user.map(UserId::raw))
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(Row::read).collect())
    }
}

impl Row {
    fn read(self) -> OriginPlay {
        let spot = || {
            Some(RadioSpot {
                known: Known::parse(self.radio_known.as_deref()?)?,
                place: u32::try_from(self.radio_place?).ok()?,
                wander: u8::try_from(self.radio_wander?).ok()?,
            })
        };
        let long = self.duration_ms.and_then(|d| u64::try_from(d).ok());
        let heard = u64::try_from(self.heard_ms).unwrap_or(0);
        let ended = self.ended.as_deref().and_then(EndReason::parse);
        OriginPlay {
            origin: self.origin.as_deref().and_then(|o| PlayOrigin::parse(o, spot())),
            // One that still plays, or whose end never came, says nothing.
            went: ended.map_or(Went::Open, |e| Went::of(e, heard, long)),
            user: self.name,
        }
    }
}
