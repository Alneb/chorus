//! Changes to the library's files as rows: the plan, its progress and its journal event
//! (docs/design/TAGS-AND-RENAMER.md). What touches the disk is chorus-services' `library_files`.

use std::collections::HashSet;

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, LibraryDirId, UserId};
use chorus_domain::library_op::{ItemChange, ItemState, OpKind, OpState};
use chorus_domain::path::LibPath;
use chorus_domain::time::UnixMs;

use crate::claim::Placed;
use crate::library::{FileFingerprint, NewLocalFile, path_str, public_id};
use crate::merge::{Actor, Decision};
use crate::{Result, Store, StoreError, WriteTx};

/// One change, without its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpRow {
    pub id: i64,
    pub uuid: String,
    pub kind: OpKind,
    pub state: OpState,
    pub user: UserId,
    pub plan_hash: String,
    /// The change this one takes back.
    pub undoes: Option<String>,
    /// The change that took this one back.
    pub undone_by: Option<String>,
    pub created_at: UnixMs,
    pub finished_at: Option<UnixMs>,
    pub counts: OpCounts,
    /// Its first file, which tells the album in a list.
    pub first: Option<String>,
}

/// Its files, by state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OpCounts {
    pub planned: u32,
    pub unchanged: u32,
    pub refused: u32,
    pub done: u32,
    pub failed: u32,
}

/// A file as it was looked at, or as a change left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSeen {
    pub fp: FileFingerprint,
    /// Of its raw tags.
    pub tags: Option<[u8; 32]>,
}

/// One file of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub file: i64,
    pub dir: LibraryDirId,
    pub path: LibPath,
    pub seen: FileSeen,
    pub change: ItemChange,
    /// `Planned`, `Unchanged` or `Refused`.
    pub state: ItemState,
    pub note: Option<String>,
}

/// One file of a change as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpItem {
    pub seq: u32,
    pub item: NewItem,
    pub after: Option<FileSeen>,
}

/// What became of a planned item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done(FileSeen),
    Failed(String),
}

fn corrupt(column: &'static str, value: impl Into<String>) -> StoreError {
    StoreError::Corrupt { table: "library_op", column, value: value.into() }
}

fn count(n: i64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn hash32(bytes: Option<Vec<u8>>) -> Option<[u8; 32]> {
    bytes.and_then(|b| b.try_into().ok())
}

impl Store {
    /// The newest changes of one kind, previews never applied left out.
    pub async fn library_ops(&self, kind: OpKind, limit: u32) -> Result<Vec<OpRow>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM library_op WHERE kind = ? AND state <> 'planned' ORDER BY id DESC LIMIT ?",
        )
        .bind(kind.as_str())
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.extend(self.library_op_row(id).await?);
        }
        Ok(out)
    }

    /// The changes a stopped server left running.
    pub async fn running_library_ops(&self) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM library_op WHERE state = 'running' ORDER BY id"#)
            .fetch_all(self.reader())
            .await?)
    }

    /// One change by its public id.
    pub async fn library_op(&self, uuid: &str) -> Result<Option<OpRow>> {
        let id = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM library_op WHERE uuid = ?"#, uuid)
            .fetch_optional(self.reader())
            .await?;
        match id {
            Some(id) => self.library_op_row(id).await,
            None => Ok(None),
        }
    }

    pub async fn library_op_row(&self, id: i64) -> Result<Option<OpRow>> {
        let Some(r) = sqlx::query!(
            r#"SELECT o.uuid, o.kind, o.state, o.user_id AS "user!: i64", o.plan_hash, o.created_at, o.finished_at,
                      (SELECT u.uuid FROM library_op u WHERE u.id = o.undoes) AS "undoes?: String",
                      (SELECT b.uuid FROM library_op b WHERE b.undoes = o.id AND b.event_id IS NOT NULL
                        ORDER BY b.id DESC LIMIT 1) AS "undone_by?: String",
                      (SELECT i.path FROM library_op_item i WHERE i.op_id = o.id ORDER BY i.seq LIMIT 1) AS "first?: String",
                      (SELECT COUNT(*) FROM library_op_item i WHERE i.op_id = o.id AND i.state = 'planned') AS "planned!: i64",
                      (SELECT COUNT(*) FROM library_op_item i WHERE i.op_id = o.id AND i.state = 'unchanged') AS "unchanged!: i64",
                      (SELECT COUNT(*) FROM library_op_item i WHERE i.op_id = o.id AND i.state = 'refused') AS "refused!: i64",
                      (SELECT COUNT(*) FROM library_op_item i WHERE i.op_id = o.id AND i.state = 'done') AS "done!: i64",
                      (SELECT COUNT(*) FROM library_op_item i WHERE i.op_id = o.id AND i.state = 'failed') AS "failed!: i64"
               FROM library_op o WHERE o.id = ?"#,
            id
        )
        .fetch_optional(self.reader())
        .await?
        else {
            return Ok(None);
        };
        Ok(Some(OpRow {
            id,
            kind: OpKind::parse(&r.kind).ok_or_else(|| corrupt("kind", r.kind.clone()))?,
            state: OpState::parse(&r.state).ok_or_else(|| corrupt("state", r.state.clone()))?,
            uuid: r.uuid,
            user: UserId::from_raw(r.user),
            plan_hash: r.plan_hash,
            undoes: r.undoes,
            undone_by: self.whole_undo(r.undone_by).await?,
            created_at: UnixMs(r.created_at),
            finished_at: r.finished_at.map(UnixMs),
            first: r.first,
            counts: OpCounts {
                planned: count(r.planned),
                unchanged: count(r.unchanged),
                refused: count(r.refused),
                done: count(r.done),
                failed: count(r.failed),
            },
        }))
    }

    /// An undo of some of the files, or one that left files as they were, hasn't undone the change: another can be asked for.
    async fn whole_undo(&self, undo: Option<String>) -> Result<Option<String>> {
        let Some(undo) = undo else { return Ok(None) };
        let left: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM library_op o JOIN library_op_item i ON i.op_id = o.id AND i.state = 'failed'
             WHERE o.uuid = ?1)
             OR EXISTS (SELECT 1 FROM library_op o JOIN library_op_item i ON i.op_id = o.undoes AND i.state = 'done'
             WHERE o.uuid = ?1 AND i.file_id NOT IN (
               SELECT g.file_id FROM library_op b JOIN library_op_item g ON g.op_id = b.id
               WHERE b.undoes = o.undoes AND (g.state = 'done' OR (g.state = 'planned' AND b.state = 'running'))))",
        )
        .bind(&undo)
        .fetch_one(self.reader())
        .await?;
        Ok((!left).then_some(undo))
    }

    /// The files of a change that its undos have given back.
    pub async fn library_op_given_back(&self, op: i64) -> Result<HashSet<i64>> {
        let files: Vec<i64> = sqlx::query_scalar(
            "SELECT i.file_id FROM library_op b JOIN library_op_item i ON i.op_id = b.id AND i.state = 'done'
             WHERE b.undoes = ?",
        )
        .bind(op)
        .fetch_all(self.reader())
        .await?;
        Ok(files.into_iter().collect())
    }

    /// A change's files in order, after `after` (none: from the first), in one state or any.
    pub async fn library_op_items(
        &self,
        op: i64,
        state: Option<ItemState>,
        after: Option<u32>,
        limit: u32,
    ) -> Result<Vec<OpItem>> {
        let (state, after, limit) = (state.map(ItemState::as_str), after.map_or(-1, i64::from), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT seq AS "seq!: i64", file_id AS "file!: i64", dir_id AS "dir!: i64", path, size, mtime_ms,
                      tags_hash AS "tags_hash?: Vec<u8>", change, state, note, after_size, after_mtime_ms,
                      after_tags_hash AS "after_tags_hash?: Vec<u8>"
               FROM library_op_item
               WHERE op_id = ?1 AND (?2 IS NULL OR state = ?2) AND seq > ?3 ORDER BY seq LIMIT ?4"#,
            op,
            state,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let fp = |size: i64, mtime: i64| FileFingerprint {
                    size: u64::try_from(size).unwrap_or(0),
                    mtime: UnixMs(mtime),
                };
                let after = r.after_size.zip(r.after_mtime_ms);
                Ok(OpItem {
                    seq: count(r.seq),
                    after: after.map(|(s, m)| FileSeen { fp: fp(s, m), tags: hash32(r.after_tags_hash) }),
                    item: NewItem {
                        file: r.file,
                        dir: LibraryDirId::from_raw(r.dir),
                        path: LibPath::existing(&r.path).map_err(|_| corrupt("path", r.path.clone()))?,
                        seen: FileSeen { fp: fp(r.size, r.mtime_ms), tags: hash32(r.tags_hash) },
                        change: serde_json::from_str(&r.change).map_err(|_| corrupt("change", r.change.clone()))?,
                        state: ItemState::parse(&r.state).ok_or_else(|| corrupt("state", r.state.clone()))?,
                        note: r.note,
                    },
                })
            })
            .collect()
    }
}

impl WriteTx {
    /// Keep a plan; its row id. Previews older than `forget_before` go.
    pub async fn plan_library_op(
        &mut self,
        (kind, user, undoes): (OpKind, UserId, Option<i64>),
        plan_hash: &str,
        items: &[NewItem],
        forget_before: UnixMs,
    ) -> Result<i64> {
        sqlx::query!("DELETE FROM library_op WHERE state = 'planned' AND created_at < ?", forget_before.0)
            .execute(self.conn())
            .await?;
        let (uuid, kind, user, now) = (public_id(), kind.as_str(), user.raw(), self.now().0);
        let op = sqlx::query_scalar!(
            r#"INSERT INTO library_op (uuid, kind, user_id, plan_hash, undoes, created_at)
               VALUES (?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            kind,
            user,
            plan_hash,
            undoes,
            now
        )
        .fetch_one(self.conn())
        .await?;
        for (seq, i) in (0_i64..).zip(items) {
            let change = serde_json::to_string(&i.change).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
            let path = path_str(&i.path)?;
            let (dir, size, mtime) = (i.dir.raw(), raw_size(i.seen.fp), i.seen.fp.mtime.0);
            let (tags, state) = (i.seen.tags.as_ref().map(|t| &t[..]), i.state.as_str());
            sqlx::query!(
                "INSERT INTO library_op_item (op_id, seq, file_id, dir_id, path, size, mtime_ms, tags_hash, change, state, note)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                op,
                seq,
                i.file,
                dir,
                path,
                size,
                mtime,
                tags,
                change,
                state,
                i.note
            )
            .execute(self.conn())
            .await?;
        }
        Ok(op)
    }

    /// Start a planned change, exactly once and exactly the plan that was seen.
    pub async fn start_library_op(&mut self, op: i64, plan_hash: &str) -> Result<()> {
        let started = sqlx::query!(
            "UPDATE library_op SET state = 'running' WHERE id = ? AND state = 'planned' AND plan_hash = ?",
            op,
            plan_hash
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if started == 0 {
            return Err(StoreError::Conflict("this preview was applied already, or is not the one you saw".into()));
        }
        Ok(())
    }

    /// Record what became of one file.
    pub async fn library_op_item_done(&mut self, op: i64, seq: u32, outcome: &Outcome) -> Result<()> {
        let seq = i64::from(seq);
        match outcome {
            Outcome::Done(now) => {
                let (size, mtime) = (raw_size(now.fp), now.fp.mtime.0);
                let tags = now.tags.as_ref().map(|t| &t[..]);
                sqlx::query!(
                    "UPDATE library_op_item SET state = 'done', after_size = ?, after_mtime_ms = ?, after_tags_hash = ?
                     WHERE op_id = ? AND seq = ?",
                    size,
                    mtime,
                    tags,
                    op,
                    seq
                )
                .execute(self.conn())
                .await?;
            }
            Outcome::Failed(why) => {
                sqlx::query!(
                    "UPDATE library_op_item SET state = 'failed', note = ? WHERE op_id = ? AND seq = ?",
                    why,
                    op,
                    seq
                )
                .execute(self.conn())
                .await?;
            }
        }
        Ok(())
    }

    /// End a running change as `state`, with a journal event when it changed any file.
    pub async fn finish_library_op(&mut self, op: i64, state: OpState) -> Result<()> {
        let row = sqlx::query!(
            r#"SELECT uuid, kind, user_id AS "user!: i64", undoes,
                      (SELECT COUNT(*) FROM library_op_item i WHERE i.op_id = o.id AND i.state = 'done') AS "done!: i64"
               FROM library_op o WHERE id = ?"#,
            op
        )
        .fetch_one(self.conn())
        .await?;
        let event = if row.done > 0 {
            let actor = Actor::User(UserId::from_raw(row.user));
            let why = Decision::by_hand(&actor);
            let payload = serde_json::json!({ "op": row.uuid, "files": row.done, "undo": row.undoes.is_some() });
            Some(self.write_event(&public_id(), &row.kind, &actor, &payload, &why, None).await?)
        } else {
            None
        };
        if let (Some(event), Some(undoes)) = (event, row.undoes) {
            sqlx::query!(
                "UPDATE event SET undone_by = ? WHERE id = (SELECT event_id FROM library_op WHERE id = ?)",
                event,
                undoes
            )
            .execute(self.conn())
            .await?;
        }
        let (state, now) = (state.as_str(), self.now().0);
        sqlx::query!(
            "UPDATE library_op SET state = ?, finished_at = ?, event_id = ? WHERE id = ?",
            state,
            now,
            event,
            op
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Where the file is already, when its tags are as chorus itself wrote them (`library_op`): they
    /// were written from the song, so they don't make it another one, whose plays and likes would be
    /// lost. Its track takes the title the file now prints.
    pub(crate) async fn written_here(&mut self, dir: i64, f: &NewLocalFile) -> Result<Option<Placed>> {
        let Some(raw) = &f.raw_tags else { return Ok(None) };
        let (path, hash) = (path_str(&f.path)?, &raw.hash[..]);
        let Some(at) = sqlx::query!(
            r#"SELECT c.recording_id AS "recording!: i64", t.id AS "track!: i64", t.release_id AS "release!: i64", t.title
               FROM file f JOIN copy c ON c.file_id = f.id AND c.segment_start_ms IS NULL
               JOIN track t ON t.id = c.track_id
               WHERE f.dir_id = ?1 AND f.path = ?2
                 AND EXISTS (SELECT 1 FROM library_op_item i JOIN library_op o ON o.id = i.op_id
                             WHERE i.file_id = f.id AND (i.state = 'done' AND i.after_tags_hash = ?3
                                   -- Being written now: renamed, and the log says so in a moment.
                                   OR i.state = 'planned' AND o.state = 'running'))"#,
            dir,
            path,
            hash
        )
        .fetch_optional(self.conn())
        .await?
        else {
            return Ok(None);
        };
        if at.title != f.tags.title {
            sqlx::query!("UPDATE track SET title = ? WHERE id = ?", f.tags.title, at.track)
                .execute(self.conn())
                .await?;
            self.record(Change::Release { id: Id::from_raw(at.release), op: Op::Upsert });
        }
        // The number too, unless a person moved the song by hand.
        if let Some(number) = f.tags.track {
            let done = sqlx::query(
                "UPDATE track SET position = ?1, number = ?2 WHERE id = ?3 AND position IS NOT ?1
                   AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'track' AND o.id = track.id)",
            )
            .bind(i64::from(number))
            .bind(f.tags.edition.number.clone().unwrap_or_else(|| number.to_string()))
            .bind(at.track)
            .execute(self.conn())
            .await?;
            if done.rows_affected() > 0 {
                self.record(Change::Release { id: Id::from_raw(at.release), op: Op::Upsert });
            }
        }
        Ok(Some(Placed { release: Some(at.release), recording: at.recording, track: at.track }))
    }
}

fn raw_size(fp: FileFingerprint) -> i64 {
    i64::try_from(fp.size).unwrap_or(i64::MAX)
}
