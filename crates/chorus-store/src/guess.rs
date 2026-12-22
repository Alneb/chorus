//! What chorus believes a song known only by name is: how its last lookup ended, and the kept best
//! guess when no stream was sure (docs/REFACTOR-one-catalogue.md §4). For playlist entries
//! (`playlist_entry_lookup`, `entry_guess`) and listen texts (`listen_lookup`, `text_guess`).

use std::collections::HashMap;

use chorus_domain::id::{Id, PlaylistEntryId, RecordingId, UserId};
use chorus_domain::link::StreamLookup;
use chorus_domain::listen::MessyKey;

use crate::browse::id_list;
use crate::scrobble::corrupt;
use crate::{Result, Store, StoreError, WriteTx};

/// A kept best guess: the recording it plays, and the provider rows it was chosen from (JSON as
/// the services wrote it; this crate never reads inside).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptGuess {
    pub recording: RecordingId,
    pub others: String,
}

fn lookup(table: &'static str, s: String) -> Result<StreamLookup> {
    StreamLookup::parse(&s).ok_or_else(|| corrupt(table, "outcome", s))
}

fn keys_json(keys: &[&MessyKey]) -> Result<String> {
    let raw: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
    serde_json::to_string(&raw).map_err(|e| StoreError::Db(sqlx::Error::Encode(Box::new(e))))
}

impl Store {
    /// How the last stream lookup of each of these entries ended; never-tried ones are absent.
    pub async fn entry_lookups(&self, entries: &[PlaylistEntryId]) -> Result<HashMap<PlaylistEntryId, StreamLookup>> {
        let raw: Vec<i64> = entries.iter().map(|e| e.raw()).collect();
        let list = id_list(&raw)?;
        let rows = sqlx::query!(
            r#"SELECT l.entry_id AS "entry!: i64", l.outcome FROM playlist_entry_lookup l
               WHERE l.entry_id IN (SELECT value FROM json_each(?))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| Ok((Id::from_raw(r.entry), lookup("playlist_entry_lookup", r.outcome)?))).collect()
    }

    /// The kept guesses of these entries.
    pub async fn entry_guesses(&self, entries: &[PlaylistEntryId]) -> Result<HashMap<PlaylistEntryId, KeptGuess>> {
        let raw: Vec<i64> = entries.iter().map(|e| e.raw()).collect();
        let list = id_list(&raw)?;
        let rows = sqlx::query!(
            r#"SELECT g.entry_id AS "entry!: i64", g.recording_id AS "recording!: i64", g.others FROM entry_guess g
               WHERE g.entry_id IN (SELECT value FROM json_each(?))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (Id::from_raw(r.entry), KeptGuess { recording: Id::from_raw(r.recording), others: r.others }))
            .collect())
    }

    /// How the last stream lookup of each of `user`'s texts ended, by text key; never-tried ones
    /// are absent.
    pub async fn text_lookups(&self, user: UserId, keys: &[&MessyKey]) -> Result<HashMap<String, StreamLookup>> {
        let (u, list) = (user.raw(), keys_json(keys)?);
        let rows = sqlx::query!(
            r#"SELECT l.messy_key, l.outcome FROM listen_lookup l
               WHERE l.user_id = ? AND l.messy_key IN (SELECT value FROM json_each(?))"#,
            u,
            list
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| Ok((r.messy_key, lookup("listen_lookup", r.outcome)?))).collect()
    }

    /// The song each of `user`'s texts is linked to, by text key; unlinked ones are absent.
    pub async fn text_links(
        &self,
        user: UserId,
        keys: &[&MessyKey],
    ) -> Result<HashMap<String, chorus_domain::id::RecordingId>> {
        let (u, list) = (user.raw(), keys_json(keys)?);
        let rows = sqlx::query!(
            r#"SELECT messy_key, recording_id AS "recording!: i64" FROM listen_link
               WHERE user_id = ? AND messy_key IN (SELECT value FROM json_each(?))"#,
            u,
            list
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| (r.messy_key, Id::from_raw(r.recording))).collect())
    }

    /// The kept guesses of `user`'s texts, by text key.
    pub async fn text_guesses(&self, user: UserId, keys: &[&MessyKey]) -> Result<HashMap<String, KeptGuess>> {
        let (u, list) = (user.raw(), keys_json(keys)?);
        let rows = sqlx::query!(
            r#"SELECT g.messy_key, g.recording_id AS "recording!: i64", g.others FROM text_guess g
               WHERE g.user_id = ? AND g.messy_key IN (SELECT value FROM json_each(?))"#,
            u,
            list
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.messy_key, KeptGuess { recording: Id::from_raw(r.recording), others: r.others }))
            .collect())
    }
}

impl WriteTx {
    /// Keep (or replace) an entry's best guess.
    pub async fn keep_entry_guess(&mut self, entry: PlaylistEntryId, guess: &KeptGuess) -> Result<()> {
        let (e, r, others, now) = (entry.raw(), guess.recording.raw(), guess.others.as_str(), self.now().0);
        sqlx::query!(
            "INSERT INTO entry_guess (entry_id, recording_id, others, guessed_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (entry_id) DO UPDATE SET recording_id = excluded.recording_id, others = excluded.others,
                                                  guessed_at = excluded.guessed_at",
            e,
            r,
            others,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Keep (or replace) the best guess for `user`'s text `key`.
    pub async fn keep_text_guess(&mut self, user: UserId, key: &MessyKey, guess: &KeptGuess) -> Result<()> {
        let (u, k, r, others, now) =
            (user.raw(), key.as_str(), guess.recording.raw(), guess.others.as_str(), self.now().0);
        sqlx::query!(
            "INSERT INTO text_guess (user_id, messy_key, recording_id, others, guessed_at) VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (user_id, messy_key) DO UPDATE SET recording_id = excluded.recording_id,
                                                            others = excluded.others, guessed_at = excluded.guessed_at",
            u,
            k,
            r,
            others,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
