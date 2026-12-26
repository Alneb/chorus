//! The end of a scan or of a change by hand: what nothing uses any more goes, what is hidden or the library's
//! is marked so, and each album gets the edition that stands for it.

use std::collections::BTreeSet;

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;

use crate::{MergeKind, Result, WriteTx};

impl WriteTx {
    /// After a scan (or any change to copies, or a song hidden): bring the library's shape in
    /// line with its copies.
    ///
    /// 1. Tracks without any copy (a retag moved the file elsewhere) are deleted; one that stands there because
    ///    the album's list has the song goes when nothing plays the song, or a file came to its place.
    /// 2. `owned` says what the library's lists name: a recording with a file here, a release with
    ///    such a track, an artist credited on such a release. What lost its last file stays, with
    ///    its listens, likes and page (DISCOVERY.md §Reachable, owned, hidden).
    /// 3. `hidden` is a person's choice about a song. A release whose every song is hidden is hidden,
    ///    and an artist whose every release is.
    /// 4. Rows that are both empty and unreferenced (no track, no copy, no listen link, no like;
    ///    for recordings also no play, playlist entry, rating, exclusion, copy preference or
    ///    curator override; no credit for artists) are deleted: leftovers of old tags, not music
    ///    anyone touched. Deleting one a user touched would unlink or drop their data.
    ///
    /// Returns the number of rows deleted, newly hidden or no longer owned.
    pub async fn settle_library(&mut self) -> Result<u64> {
        let touched = sqlx::query_scalar!(
            r#"DELETE FROM track WHERE NOT EXISTS (SELECT 1 FROM copy c WHERE c.track_id = track.id)
                 AND (listed = 0
                   OR NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = track.recording_id AND c.playable = 1)
                   OR EXISTS (SELECT 1 FROM track o JOIN copy c ON c.track_id = o.id
                               WHERE o.medium_id = track.medium_id AND o.position = track.position AND o.id <> track.id))
               RETURNING release_id AS "release!: i64""#
        )
        .fetch_all(self.conn())
        .await?;
        let mut n = touched.len() as u64;

        let recordings = sqlx::query_scalar!(
            r#"DELETE FROM recording
               WHERE NOT EXISTS (SELECT 1 FROM track t WHERE t.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM listen_link l WHERE l.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM liked k WHERE k.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM play p WHERE p.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM playlist_entry e WHERE e.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM rating r WHERE r.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM exclusion x WHERE x.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM copy_preference q WHERE q.recording_id = recording.id)
                 AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'recording' AND o.id = recording.id)
               RETURNING id AS "id!: i64""#
        )
        .fetch_all(self.conn())
        .await?;
        let flipped = sqlx::query!(
            r#"UPDATE recording SET owned = 1 - owned
               WHERE owned <> EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = recording.id AND c.kind = 'local' AND c.status = 'present')
               RETURNING id AS "id!: i64", owned AS "owned!: bool""#
        )
        .fetch_all(self.conn())
        .await?;
        for id in &recordings {
            self.record(Change::Recording { id: Id::from_raw(*id), op: Op::Delete });
        }
        for r in &flipped {
            self.record(Change::Recording { id: Id::from_raw(r.id), op: Op::Upsert });
        }
        n += (recordings.len() + flipped.iter().filter(|r| !r.owned).count()) as u64;

        let songs: Vec<i64> = flipped.iter().map(|r| r.id).collect();
        let mut changed: BTreeSet<i64> = touched.into_iter().collect();
        changed.extend(self.releases_of(&songs).await?);
        n += self.settle_releases(changed).await?;
        n += self.settle_groups().await?;
        n += self.settle_artists().await?;
        Ok(n)
    }

    /// Releases without a track go, but for one whose last track was moved out by hand: it stays, hidden,
    /// for the undo to put the track back. The rest are hidden and owned as their tracks say. `changed`:
    /// those whose tracks or songs changed, which clients refetch unless gone for them.
    async fn settle_releases(&mut self, mut changed: BTreeSet<i64>) -> Result<u64> {
        // The edits are read once: looking through all of them for each such release took a second under the writer.
        let releases: Vec<i64> = sqlx::query_scalar(
            "DELETE FROM release WHERE NOT EXISTS (SELECT 1 FROM track t WHERE t.release_id = release.id)
                AND id NOT IN (SELECT json_extract(e.payload, '$.releases[0]') FROM event e
                                WHERE e.kind = 'set_override' AND e.undone_by IS NULL
                                  AND json_extract(e.payload, '$.releases[0]') IS NOT NULL)
             RETURNING id",
        )
        .fetch_all(self.conn())
        .await?;
        let rel_hidden = sqlx::query!(
            r#"UPDATE release SET hidden = 1 - hidden
               WHERE hidden = EXISTS (SELECT 1 FROM track t JOIN recording r ON r.id = t.recording_id
                                      WHERE t.release_id = release.id AND r.hidden = 0)
               RETURNING id AS "id!: i64", hidden AS "hidden!: bool""#
        )
        .fetch_all(self.conn())
        .await?;
        // A hidden song alone doesn't keep its album in the lists.
        let rel_owned = sqlx::query!(
            r#"UPDATE release SET owned = 1 - owned
               WHERE owned <> EXISTS (SELECT 1 FROM track t JOIN copy c ON c.track_id = t.id JOIN recording r ON r.id = t.recording_id
                                      WHERE t.release_id = release.id AND c.kind = 'local' AND c.status = 'present'
                                        AND (r.hidden = 0 OR release.hidden = 1))
               RETURNING id AS "id!: i64", owned AS "owned!: bool""#
        )
        .fetch_all(self.conn())
        .await?;
        let newly: Vec<i64> = rel_hidden.iter().filter(|r| r.hidden).map(|r| r.id).collect();
        for id in releases.iter().chain(&newly) {
            self.record(Change::Release { id: Id::from_raw(*id), op: Op::Delete });
        }
        let gone: BTreeSet<i64> = releases.iter().chain(&newly).copied().collect();
        changed.extend(rel_hidden.iter().map(|r| r.id));
        changed.extend(rel_owned.iter().map(|r| r.id));
        for id in changed.into_iter().filter(|id| !gone.contains(id)) {
            self.record(Change::Release { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok((releases.len() + newly.len() + rel_owned.iter().filter(|r| !r.owned).count()) as u64)
    }

    /// Media left without tracks and groups left without releases go; every unpinned group with
    /// a choice gets its default edition: not hidden, then owned, owned lossless, then most present copies, then
    /// most tracks. Groups with one release skip the ranking.
    /// A default that changes is a sync change of the group's editions (mirrors hold the page).
    async fn settle_groups(&mut self) -> Result<u64> {
        let media =
            sqlx::query!("DELETE FROM medium WHERE NOT EXISTS (SELECT 1 FROM track t WHERE t.medium_id = medium.id)")
                .execute(self.conn())
                .await?
                .rows_affected();
        // What people marked such an album with goes with it, and their devices hear so.
        let empty: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM release_group WHERE NOT EXISTS (SELECT 1 FROM release r WHERE r.release_group_id = release_group.id)",
        )
        .fetch_all(self.conn())
        .await?;
        for group in empty {
            self.record_marks(MergeKind::ReleaseGroup, group).await?;
        }
        let groups = sqlx::query!(
            "DELETE FROM release_group WHERE NOT EXISTS (SELECT 1 FROM release r WHERE r.release_group_id = release_group.id)"
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        // Merging an edition into another album's left the album it came from showing that one (until 0.0.15).
        sqlx::query(
            "UPDATE release_group SET default_release_id = NULL, default_pinned = 0
             WHERE (SELECT r.release_group_id FROM release r WHERE r.id = default_release_id) <> id",
        )
        .execute(self.conn())
        .await?;
        let before: std::collections::HashMap<i64, Option<i64>> =
            sqlx::query!(r#"SELECT id AS "id!: i64", default_release_id AS "pick?: i64" FROM release_group"#)
                .fetch_all(self.conn())
                .await?
                .into_iter()
                .map(|r| (r.id, r.pick))
                .collect();
        sqlx::query!(
            "UPDATE release_group SET default_release_id = (
                 SELECT r.id FROM release r WHERE r.release_group_id = release_group.id
                 ORDER BY r.hidden, r.owned DESC,
                          EXISTS (SELECT 1 FROM track t JOIN copy c ON c.track_id = t.id
                                  WHERE t.release_id = r.id AND c.kind = 'local' AND c.status = 'present' AND c.lossless = 1) DESC,
                          (SELECT COUNT(*) FROM track t JOIN copy c ON c.track_id = t.id
                           WHERE t.release_id = r.id AND c.status = 'present') DESC,
                          (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) DESC,
                          r.id
                 LIMIT 1)
             WHERE default_pinned = 0
               AND (default_release_id IS NULL
                    OR (SELECT COUNT(*) FROM release r WHERE r.release_group_id = release_group.id) > 1)"
        )
        .execute(self.conn())
        .await?;
        // A new default changes the album page: clients see an album through its editions.
        let after = sqlx::query!(
            r#"SELECT g.id AS "group!: i64", g.default_release_id AS "pick?: i64", r.id AS "release!: i64"
               FROM release_group g JOIN release r ON r.release_group_id = g.id"#
        )
        .fetch_all(self.conn())
        .await?;
        for row in after.into_iter().filter(|r| before.get(&r.group).is_none_or(|b| *b != r.pick)) {
            self.record(Change::Release { id: Id::from_raw(row.release), op: Op::Upsert });
        }
        Ok(media + groups)
    }

    /// `settle_library`'s last step: unused credits and unreferenced artists deleted, the rest
    /// hidden or shown.
    async fn settle_artists(&mut self) -> Result<u64> {
        // Credits nothing uses any more go first, so their artists count as uncredited.
        sqlx::query!(
            "DELETE FROM artist_credit WHERE NOT EXISTS (SELECT 1 FROM release r WHERE r.credit_id = artist_credit.id)
                                         AND NOT EXISTS (SELECT 1 FROM recording r WHERE r.credit_id = artist_credit.id)
                                         AND NOT EXISTS (SELECT 1 FROM track t WHERE t.credit_id = artist_credit.id)
                                         AND NOT EXISTS (SELECT 1 FROM release_group g WHERE g.credit_id = artist_credit.id)"
        )
        .execute(self.conn())
        .await?;
        // Uncredited artists go, unless a user starred, rated, excluded, said how much of them they want or set a copy rule: those stay,
        // hidden, so the user's marks survive a retag.
        let artists = sqlx::query_scalar!(
            r#"DELETE FROM artist WHERE NOT EXISTS (SELECT 1 FROM artist_credit_part p WHERE p.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM credit_role c WHERE c.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM star s WHERE s.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM rating r WHERE r.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM exclusion x WHERE x.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM artist_say y WHERE y.artist_id = artist.id)
                                    AND NOT EXISTS (SELECT 1 FROM copy_rule q WHERE q.artist_id = artist.id)
               RETURNING id AS "id!: i64""#
        )
        .fetch_all(self.conn())
        .await?;
        for id in &artists {
            self.record(Change::Artist { id: Id::from_raw(*id), op: Op::Delete });
        }
        Ok(artists.len() as u64 + self.settle_artist_marks(None).await?)
    }

    /// Whether artists (these, or all) are hidden and the library's, by the albums they are credited on. How
    /// many went out of sight or out of the library.
    pub(crate) async fn settle_artist_marks(&mut self, only: Option<&[i64]>) -> Result<u64> {
        let only = only.map(crate::browse::id_list).transpose()?;
        let hidden = sqlx::query!(
            r#"UPDATE artist SET hidden = 1 - hidden
               WHERE hidden <> ifnull((SELECT min(r.hidden) FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
                                       WHERE p.artist_id = artist.id), 0)
                 AND (?1 IS NULL OR id IN (SELECT value FROM json_each(?1)))
               RETURNING id AS "id!: i64", hidden AS "hidden!: bool""#,
            only
        )
        .fetch_all(self.conn())
        .await?;
        let owned = sqlx::query!(
            r#"UPDATE artist SET owned = 1 - owned
               WHERE owned <> EXISTS (SELECT 1 FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
                                      WHERE p.artist_id = artist.id AND r.owned = 1 AND (r.hidden = 0 OR artist.hidden = 1))
                 AND (?1 IS NULL OR id IN (SELECT value FROM json_each(?1)))
               RETURNING id AS "id!: i64", owned AS "owned!: bool""#,
            only
        )
        .fetch_all(self.conn())
        .await?;
        let newly: BTreeSet<i64> = hidden.iter().filter(|a| a.hidden).map(|a| a.id).collect();
        for id in &newly {
            self.record(Change::Artist { id: Id::from_raw(*id), op: Op::Delete });
        }
        // A song's page names who wrote it, but not a hidden artist.
        for artist in &hidden {
            self.record_written_by(artist.id).await?;
        }
        let changed = hidden.iter().map(|a| a.id).chain(owned.iter().map(|a| a.id));
        for id in changed.filter(|id| !newly.contains(id)) {
            self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok((newly.len() + owned.iter().filter(|a| !a.owned).count()) as u64)
    }
}
