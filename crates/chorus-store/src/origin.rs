//! A copy's origin (`copy.provenance`, `copy.service`) read again from its file's path
//! ([`Origin::infer`]): a file the scan found moved keeps its row (`scanner::moved`) but follows its
//! new folder, and a folder name the rules learned later (`Bought/`) reaches the files already
//! there. A provenance the owner set by hand (a `user_override` on the copy) is never replaced; the
//! service still follows the path, since only provenance has an override.

use chorus_domain::asset::{Origin, Provenance, Service};
use chorus_domain::audio::Codec;
use chorus_domain::change::Change;
use chorus_domain::id::{Id, LibraryDirId};
use chorus_domain::path::LibPath;

use crate::catalog::{opt_wire, wire};
use crate::{Result, WriteTx};

impl WriteTx {
    /// Settle the origin of every local copy in library directory `dir` with what its path says
    /// ([`Origin::moved_to`]). Returns the copies changed.
    pub async fn settle_origins(&mut self, dir: LibraryDirId) -> Result<u64> {
        let d = dir.raw();
        let rows = sqlx::query!(
            r#"SELECT c.id AS "id!: i64", c.recording_id AS "rec!: i64", c.codec AS "codec!: String",
                      c.provenance AS "provenance!: String", c.service, f.path AS "path!: String",
                      EXISTS (SELECT 1 FROM user_override o
                              WHERE o.entity = 'copy' AND o.id = c.id AND o.field = 'provenance') AS "locked!: bool"
               FROM copy c JOIN file f ON f.id = c.file_id
               WHERE f.dir_id = ? AND c.kind = 'local'"#,
            d
        )
        .fetch_all(self.conn())
        .await?;
        let mut changed = 0;
        for r in rows {
            let service = opt_wire("copy", "service", r.service, Service::parse)?;
            let was = Origin { provenance: wire("copy", "provenance", r.provenance, Provenance::parse)?, service };
            // A path the index holds was valid when it was stored; one that isn't is left alone.
            let Ok(path) = LibPath::existing(&r.path) else { continue };
            let mut now = was.moved_to(Origin::infer(&path, wire("copy", "codec", r.codec, Codec::parse)?));
            if r.locked {
                now.provenance = was.provenance;
            }
            if now == was {
                continue;
            }
            let (provenance, service) = (now.provenance.as_str(), now.service.map(Service::as_str));
            sqlx::query!("UPDATE copy SET provenance = ?, service = ? WHERE id = ?", provenance, service, r.id)
                .execute(self.conn())
                .await?;
            self.record(Change::Assets { recording: Id::from_raw(r.rec) });
            changed += 1;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::asset::{Provenance, Service};
    use chorus_domain::audio::Codec;
    use chorus_domain::path::LibPath;

    use crate::testutil::{DIR, add_file, file, store};
    use crate::{Actor, Edit, Store};

    /// The copy of the one file, its origin as stored.
    async fn origin(store: &Store) -> (i64, Provenance, Option<Service>) {
        let r = sqlx::query!(
            r#"SELECT c.id AS "id!: i64", c.provenance AS "p!: String", c.service FROM copy c WHERE c.kind = 'local'"#
        )
        .fetch_one(store.reader())
        .await
        .unwrap();
        (r.id, Provenance::parse(&r.p).unwrap(), r.service.as_deref().map(|s| Service::parse(s).unwrap()))
    }

    /// Move the one file to `to`, as the scan does for a file it found moved, and settle.
    async fn move_to(store: &Store, to: &str) -> u64 {
        let mut tx = store.write().await.unwrap();
        let file = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM file"#).fetch_one(tx.conn()).await.unwrap();
        tx.file_moved(DIR, file, &LibPath::existing(to).unwrap()).await.unwrap();
        let changed = tx.settle_origins(DIR).await.unwrap();
        tx.commit().await.unwrap();
        changed
    }

    /// The owner's reorganisation (2026-12-14): a file moved by hand follows its new folder; a
    /// folder naming nothing forgets nothing; the owner's own choice stays wherever the file goes.
    #[tokio::test]
    async fn a_moved_file_follows_its_folder_unless_the_owner_said_otherwise() {
        let (store, _dir) = store().await;
        add_file(&store, &file("Spotify/A/B (2020)/01.ogg", "One", 1, Codec::Vorbis)).await;
        let (copy, p, s) = origin(&store).await;
        assert_eq!((p, s), (Provenance::Download, Some(Service::Spotify)), "read from the folder at first sight");

        assert_eq!(move_to(&store, "YTMusic/A/B (2020)/01.ogg").await, 1);
        let (_, p, s) = origin(&store).await;
        assert_eq!((p, s), (Provenance::Download, Some(Service::YouTubeMusic)), "Spotify/ → YTMusic/");
        assert_eq!(move_to(&store, "Imports/A/B/01.ogg").await, 0, "a folder naming nothing forgets nothing");
        assert_eq!(move_to(&store, "CDs/A/B (2020)/01.ogg").await, 1);
        let (_, p, s) = origin(&store).await;
        assert_eq!((p, s), (Provenance::Transcode, None), "a lossy file among the CDs");

        let mut tx = store.write().await.unwrap();
        tx.edit(&Edit::CopyProvenance(chorus_domain::id::Id::from_raw(copy), Provenance::Purchase), &Actor::Auto)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(move_to(&store, "Spotify/A/B (2020)/01.ogg").await, 1, "the service still follows the folder");
        let (_, p, s) = origin(&store).await;
        assert_eq!((p, s), (Provenance::Purchase, Some(Service::Spotify)), "the owner's provenance stays");
        assert_eq!(move_to(&store, "YTMusic/A/B (2020)/01.ogg").await, 1);
        assert_eq!(origin(&store).await.2, Some(Service::YouTubeMusic), "the service follows the path");
    }

    /// A folder the rules learned after the files were indexed (`Bought/`, 2026-12-14) reaches them
    /// at the next scan, without the files changing.
    #[tokio::test]
    async fn a_folder_the_rules_learned_reaches_the_files_already_there() {
        let (store, _dir) = store().await;
        add_file(&store, &file("Bought/A/B (2007)/01.flac", "One", 1, Codec::Flac)).await;
        let mut tx = store.write().await.unwrap();
        sqlx::query!("UPDATE copy SET provenance = 'unknown', service = NULL").execute(tx.conn()).await.unwrap();
        assert_eq!(tx.settle_origins(DIR).await.unwrap(), 1);
        assert_eq!(tx.settle_origins(DIR).await.unwrap(), 0, "settled: nothing more to do");
        tx.commit().await.unwrap();
        assert_eq!(origin(&store).await.1, Provenance::Purchase);
    }
}
