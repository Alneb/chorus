//! Finding or making the artists a file names, and the credits they form.

use chorus_domain::change::{Change, Op};
use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::entity::Artist;
use chorus_domain::id::Id;
use chorus_domain::key::{KeyKind, NameKey, sort_key};

use super::{TagArtist, credit_key, public_id};
use crate::{Result, WriteTx};

impl WriteTx {
    /// Resolve every part of a tag credit to an artist, creating artists that don't exist yet.
    pub(crate) async fn resolve_artists(
        &mut self,
        parts: &[TagArtist],
        source: AliasSource,
    ) -> Result<Vec<Id<Artist>>> {
        let mut ids = Vec::with_capacity(parts.len());
        for p in parts {
            ids.push(self.resolve_artist(p, source).await?);
        }
        Ok(ids)
    }

    async fn resolve_artist(&mut self, a: &TagArtist, source: AliasSource) -> Result<Id<Artist>> {
        let mbid = a.mbid.map(|m| m.to_string());
        if let Some(m) = &mbid
            && let Some(id) = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM artist WHERE mbid = ?"#, m)
                .fetch_optional(self.conn())
                .await?
        {
            self.insert_artist_alias(id, &a.name, source, false).await?;
            return Ok(Id::from_raw(id));
        }
        // An MBID kept by a merge (`merge.rs::keep_artist_mbid`): the artist it went into.
        if let Some(m) = &mbid
            && let Some(id) = sqlx::query_scalar!(
                r#"SELECT artist_id AS "id!: i64" FROM external_id
                   WHERE namespace = 'mb' AND value = ? AND artist_id IS NOT NULL ORDER BY id LIMIT 1"#,
                m
            )
            .fetch_optional(self.conn())
            .await?
        {
            self.insert_artist_alias(id, &a.name, source, false).await?;
            return Ok(Id::from_raw(id));
        }
        // Same name key, and no conflicting MBID: the same artist. (Two different artists sharing
        // a name are told apart by MusicBrainz later; tags alone can't.)
        let key = NameKey::artist(&a.name);
        let key = key.as_str();
        let by_name = sqlx::query_scalar!(
            r#"SELECT a.id AS "id!: i64" FROM artist a JOIN artist_alias al ON al.artist_id = a.id
               WHERE al.key = ? AND (a.mbid IS NULL OR ? IS NULL OR a.mbid = ?)
               ORDER BY a.id LIMIT 1"#,
            key,
            mbid,
            mbid
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(id) = by_name {
            if mbid.is_some() {
                sqlx::query!("UPDATE artist SET mbid = ? WHERE id = ? AND mbid IS NULL", mbid, id)
                    .execute(self.conn())
                    .await?;
                self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
            }
            self.insert_artist_alias(id, &a.name, source, false).await?;
            return Ok(Id::from_raw(id));
        }
        let now = self.now().0;
        let uuid = public_id();
        let id = sqlx::query_scalar!(
            "INSERT INTO artist (uuid, mbid, created_at) VALUES (?, ?, ?) RETURNING id",
            uuid,
            mbid,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let id = self.own_id("artist", id).await?;
        self.insert_artist_alias(id, &a.name, source, true).await?;
        self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
        Ok(Id::from_raw(id))
    }

    /// The one place an artist alias is written: its name key and sort key are computed here. A new
    /// artist's first name is primary; another spelling of a known one is not (`Aliases::add`'s
    /// precedence rule decides promotions when a better source arrives, in M4).
    pub(crate) async fn insert_artist_alias(
        &mut self,
        id: i64,
        text: &str,
        source: AliasSource,
        primary: bool,
    ) -> Result<()> {
        let src = source.as_str();
        let key = NameKey::artist(text);
        let key = key.as_str();
        let sort = sort_key(text, KeyKind::Artist);
        let kind = AliasKind::Name.as_str();
        sqlx::query!(
            "INSERT OR IGNORE INTO artist_alias (artist_id, text, key, sort_key, kind, source, is_primary)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            id,
            text,
            key,
            sort,
            kind,
            src,
            primary
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The shared credit row for these parts, created on first use (one row per distinct credit).
    pub(crate) async fn credit_for(&mut self, parts: &[TagArtist], artists: &[Id<Artist>]) -> Result<i64> {
        let key = credit_key(parts, artists);
        if let Some(id) = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM artist_credit WHERE key = ?"#, key)
            .fetch_optional(self.conn())
            .await?
        {
            return Ok(id);
        }
        let uuid = public_id();
        let id = sqlx::query_scalar!("INSERT INTO artist_credit (uuid, key) VALUES (?, ?) RETURNING id", uuid, key)
            .fetch_one(self.conn())
            .await?;
        for (pos, (p, a)) in parts.iter().zip(artists).enumerate() {
            let pos = i64::try_from(pos).unwrap_or(i64::MAX);
            let artist = a.raw();
            sqlx::query!(
                "INSERT INTO artist_credit_part (credit_id, position, artist_id, credited_as, join_phrase) VALUES (?, ?, ?, ?, ?)",
                id,
                pos,
                artist,
                p.name,
                p.join
            )
            .execute(self.conn())
            .await?;
        }
        Ok(id)
    }
}
