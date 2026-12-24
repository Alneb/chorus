//! The labels albums came out on [G-057] (docs/design/STORE.md, "Labels"): each label once, however the sources spell
//! it, and the editions on it.
//!
//! `release_label` is derived: [`settle`] writes one edition's rows from its label claims whenever they change
//! (`claim.rs`), and [`fill`] at the start for editions that have none yet. An album shows the labels of its edition
//! in front, or of the first other one that names any; its label's page lists it by the same rule.

use std::collections::HashMap;

use chorus_domain::entity::ReleaseGroup;
use chorus_domain::id::Id;
use chorus_domain::key::NameKey;
use chorus_metadata::model::{EntityKind, FieldId, ReleaseField};
use sqlx::{SqliteConnection, SqlitePool};

use crate::browse::id_list;
use crate::claim::read_claims;
use crate::library_tags::all_said;
use crate::{AlbumRow, Result, Store};

/// The labels each album shows (`g` = the album, `l` = the label, `rl.id` = their order). The `+` has the edition
/// found first, not every edition on the label for every album.
const SHOWN: &str = "release_group g
     JOIN release_label rl ON rl.release_id = (
         SELECT n.id FROM release n JOIN release_group a ON a.id = n.release_group_id
         WHERE n.release_group_id = g.id AND n.hidden = 0
           AND EXISTS (SELECT 1 FROM release_label o WHERE o.release_id = n.id)
         ORDER BY n.owned DESC, (n.id IS a.default_release_id) DESC, n.id LIMIT 1)
     JOIN label l ON l.id = +rl.label_id";

/// The edition here that stands for each album (`g` = the album, `r` = the edition, `ra` = its title, `y` = its year).
pub(crate) const IN_FRONT: &str = "JOIN album_front f ON f.release_group_id = g.id
     JOIN release r ON r.id = f.release_id AND r.owned = 1
     JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
     JOIN release_year y ON y.release_id = r.id";

/// Signs that tell two names apart, which a name's key leaves out.
const TELLING: &str = "+#$%=";

/// What the spellings of one label have in common: case, spaces, dots, dashes and "&" for "and" make no other label.
/// Every word does, "Records" too: without an id nobody can say that "Quay" and "Quay Records" are one.
/// `None` for a name without anything to read.
fn label_key(name: &str) -> Option<String> {
    let words = NameKey::text(name);
    if words.is_empty() {
        // Only signs: they are its name.
        return Some(NameKey::artist(name).into_string()).filter(|k| !k.is_empty());
    }
    let signs: String = name.chars().filter(|c| TELLING.contains(*c)).collect();
    Some(if signs.is_empty() { words.into_string() } else { format!("{words} {signs}") })
}

/// The label of this name, made when it is the first of its spellings.
async fn label_named(conn: &mut SqliteConnection, name: &str) -> Result<Option<i64>> {
    let Some(key) = label_key(name) else { return Ok(None) };
    sqlx::query("INSERT INTO label (key, name) VALUES (?, ?) ON CONFLICT (key) DO NOTHING")
        .bind(&key)
        .bind(name.trim())
        .execute(&mut *conn)
        .await?;
    Ok(sqlx::query_scalar("SELECT id FROM label WHERE key = ?").bind(&key).fetch_optional(conn).await?)
}

/// Write the labels an edition's claims name. Returns whether they are others than before.
pub(crate) async fn settle(conn: &mut SqliteConnection, release: i64) -> Result<bool> {
    let field = FieldId::Release(ReleaseField::Label);
    let claims = read_claims(&mut *conn, EntityKind::Release, release, Some(field)).await?;
    let mut wanted: Vec<i64> = Vec::new();
    for name in all_said(ReleaseField::Label, &claims) {
        if let Some(label) = label_named(&mut *conn, &name).await?
            && !wanted.contains(&label)
        {
            wanted.push(label);
        }
    }
    let written: Vec<i64> = sqlx::query_scalar("SELECT label_id FROM release_label WHERE release_id = ? ORDER BY id")
        .bind(release)
        .fetch_all(&mut *conn)
        .await?;
    if written == wanted {
        return Ok(false);
    }
    sqlx::query("DELETE FROM release_label WHERE release_id = ?").bind(release).execute(&mut *conn).await?;
    for label in wanted {
        sqlx::query("INSERT INTO release_label (release_id, label_id) VALUES (?, ?)")
            .bind(release)
            .bind(label)
            .execute(&mut *conn)
            .await?;
    }
    Ok(true)
}

/// Write the labels of every edition whose claims name one and that has none written (the first start after the
/// migration: all of them).
pub(crate) async fn fill(writer: &SqlitePool) -> Result<()> {
    let mut tx = writer.begin().await?;
    // "[no label]" names none.
    let unwritten: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT c.release_id FROM claim c
         WHERE c.field = 'label' AND c.superseded_at IS NULL AND c.release_id IS NOT NULL AND c.value NOT LIKE '[%]'
           AND NOT EXISTS (SELECT 1 FROM release_label rl WHERE rl.release_id = c.release_id)
         ORDER BY c.release_id",
    )
    .fetch_all(&mut *tx)
    .await?;
    for release in unwritten {
        settle(&mut tx, release).await?;
    }
    tx.commit().await?;
    Ok(())
}

impl Store {
    /// The labels an album came out on.
    pub async fn album_labels(&self, album: Id<ReleaseGroup>) -> Result<Vec<String>> {
        Ok(self.labels_of(&[album.raw()]).await?.remove(&album.raw()).unwrap_or_default())
    }

    /// [`Self::album_labels`] of many albums; one without a label is left out.
    pub(crate) async fn labels_of(&self, albums: &[i64]) -> Result<HashMap<i64, Vec<String>>> {
        let sql = format!(
            "SELECT g.id, l.name FROM {SHOWN} WHERE g.id IN (SELECT value FROM json_each(?)) ORDER BY g.id, rl.id"
        );
        let rows: Vec<(i64, String)> =
            sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id_list(albums)?).fetch_all(self.reader()).await?;
        let mut labels: HashMap<i64, Vec<String>> = HashMap::new();
        for (album, name) in rows {
            labels.entry(album).or_default().push(name);
        }
        Ok(labels)
    }

    /// One page of the albums here on the label of this name, in any spelling: the latest first, those of no known
    /// year last.
    pub async fn label_albums(&self, name: &str, limit: u32, offset: u32) -> Result<Vec<AlbumRow>> {
        let Some(key) = label_key(name) else { return Ok(Vec::new()) };
        // Each album with an edition on it, and of those the ones that show it.
        let sql = format!(
            "SELECT r.id FROM {SHOWN}
               {IN_FRONT}
             WHERE l.key = ?1
               AND g.id IN (SELECT o.release_group_id FROM label k JOIN release_label ol ON ol.label_id = k.id
                            JOIN release o ON o.id = ol.release_id WHERE k.key = ?1)
             ORDER BY y.year IS NULL, y.year DESC, ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, r.id LIMIT ?2 OFFSET ?3"
        );
        let ids: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(key)
            .bind(i64::from(limit))
            .bind(i64::from(offset))
            .fetch_all(self.reader())
            .await?;
        self.album_rows(&ids).await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::catalog::HiddenRows;
    use chorus_domain::release::PartialDate;
    use chorus_metadata::model::{RecordKind, RecordRef, Share, Source};

    use super::*;
    use crate::claim::{NewClaim, Origin};
    use crate::merge::{Actor, Decision, MergeKind};
    use crate::testutil::{add_file, file, store};

    /// An album of one song: its edition and itself.
    async fn album(store: &Store, name: &str, year: Option<i32>) -> (i64, Id<ReleaseGroup>) {
        let mut song = file(&format!("Sync/{name}/1.opus"), &format!("Song of {name}"), 1, Codec::Opus);
        song.tags.album = name.to_owned();
        song.tags.edition.date = year.and_then(PartialDate::year_only);
        add_file(store, &song).await;
        let (release, group): (i64, i64) = sqlx::query_as(
            "SELECT r.id, r.release_group_id FROM release r JOIN release_alias a ON a.release_id = r.id WHERE a.text = ?",
        )
        .bind(name)
        .fetch_one(store.reader())
        .await
        .unwrap();
        (release, Id::from_raw(group))
    }

    /// A record of the edition's own says these labels, in place of what it said before.
    async fn says(store: &Store, release: i64, labels: &[&str]) {
        let mut tx = store.write().await.unwrap();
        let record = RecordRef::new(Source::Discogs, RecordKind::Release, release.to_string()).unwrap();
        let row = tx.put_payload(&record, "{}").await.unwrap();
        let claim = |value: &&str| NewClaim {
            field: FieldId::Release(ReleaseField::Label),
            entity: release,
            value: (*value).to_owned(),
            source: Source::Discogs,
            share: Share::FULL,
        };
        tx.put_claims(Origin::Record(row), &labels.iter().map(claim).collect::<Vec<_>>()).await.unwrap();
        tx.commit().await.unwrap();
    }

    async fn on(store: &Store, label: &str) -> Vec<String> {
        store.label_albums(label, 50, 0).await.unwrap().into_iter().map(|a| a.name).collect()
    }

    async fn count(store: &Store, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(store.reader()).await.unwrap()
    }

    #[test]
    fn only_spellings_of_one_name_are_one_label() {
        let same = |a: &str, b: &str| label_key(a) == label_key(b);
        for (a, b) in [
            ("Ninja Tune", "NINJA  TUNE"),
            ("Ninja Tune", " ninja-tune "),
            ("R & S Records", "R&S records"),
            ("Rock & Folk", "Rock and Folk"),
            ("L.A.B. Records", "LAB Records"),
            ("Don't", "Don’t"),
        ] {
            assert!(same(a, b), "{a} = {b}");
        }
        for (a, b) in [
            ("Quay", "Quay Records"),
            ("Quay Records", "Quay Recordings"),
            ("Quay Ltd", "Quay"),
            ("4AD", "4 AD"),
            ("M", "M+"),
            ("Lucía", "Lucia"),
            ("Quay", "Quay 2"),
            ("!!!", "???"),
        ] {
            assert!(!same(a, b), "{a} is not {b}");
        }
        assert_eq!((label_key(""), label_key("  ")), (None, None));
    }

    #[tokio::test]
    async fn a_label_lists_its_albums_the_latest_first() {
        let (store, _dir) = store().await;
        let (old, group) = album(&store, "Old", Some(1999)).await;
        for (name, year) in [("Undated", None), ("New", Some(2012)), ("Another", Some(2012))] {
            let (release, _) = album(&store, name, year).await;
            says(&store, release, &["QUAY"]).await;
        }
        says(&store, old, &["Quay", "Harbour & Sons", "quay"]).await;
        assert_eq!(on(&store, "quay").await, ["Another", "New", "Old", "Undated"]);
        assert_eq!(on(&store, "Harbour and Sons").await, ["Old"]);
        assert_eq!(on(&store, "Quay Records").await, [""; 0]);
        assert_eq!(on(&store, "").await, [""; 0]);
        let second: Vec<_> = store.label_albums("Quay", 2, 1).await.unwrap().into_iter().map(|a| a.name).collect();
        assert_eq!(second, ["New", "Old"]);
        // Each once, by the name it was first met under.
        assert_eq!(store.album_labels(group).await.unwrap(), ["QUAY", "Harbour & Sons"]);
        let row = store.release_groups(&[group], HiddenRows::Exclude).await.unwrap().remove(0);
        assert_eq!(row.labels, ["QUAY", "Harbour & Sons"]);
    }

    /// The source corrected itself: the album leaves the label, and every client hears of it. The same again is no
    /// change.
    #[tokio::test]
    async fn an_album_follows_what_is_said_of_it() {
        let (store, _dir) = store().await;
        let (release, group) = album(&store, "One", None).await;
        says(&store, release, &["Quay"]).await;
        let since = count(&store, "SELECT MAX(seq) FROM change").await;
        says(&store, release, &["Harbour"]).await;
        assert_eq!((on(&store, "Quay").await.len(), on(&store, "Harbour").await.len()), (0, 1));
        let told: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM change WHERE seq > ? AND entity = 'release'")
            .bind(since)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(told, 1);
        let since = count(&store, "SELECT MAX(seq) FROM change").await;
        says(&store, release, &["Harbour"]).await;
        assert_eq!(count(&store, "SELECT MAX(seq) FROM change").await, since);
        says(&store, release, &["[no label]"]).await;
        assert_eq!(store.album_labels(group).await.unwrap(), [""; 0]);
    }

    /// A library from before the tables were written.
    #[tokio::test]
    async fn the_first_start_writes_what_was_said_before() {
        let (store, _dir) = store().await;
        let (release, _) = album(&store, "One", None).await;
        says(&store, release, &["Quay", "Harbour"]).await;
        for sql in ["DELETE FROM release_label", "DELETE FROM label"] {
            sqlx::query(sql).execute(&store.writer).await.unwrap();
        }
        assert_eq!(on(&store, "Quay").await, [""; 0]);
        fill(&store.writer).await.unwrap();
        assert_eq!((on(&store, "Quay").await, on(&store, "Harbour").await), (vec!["One".into()], vec!["One".into()]));
        fill(&store.writer).await.unwrap();
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release_label").await, 2, "written once");
    }

    /// The album's page and its label's agree on which edition's labels are the album's.
    #[tokio::test]
    async fn an_album_is_on_the_label_of_the_edition_in_front() {
        let (store, _dir) = store().await;
        let (first, group) = album(&store, "One", None).await;
        let (second, other) = album(&store, "Two", None).await;
        says(&store, second, &["Harbour"]).await;
        let mut tx = store.write().await.unwrap();
        tx.merge(MergeKind::ReleaseGroup, other.raw(), group.raw(), &Decision::by_hand(&Actor::Scan)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.album_labels(group).await.unwrap(), ["Harbour"], "the edition in front names none");
        assert_eq!(on(&store, "Harbour").await, ["One"]);
        says(&store, first, &["Quay"]).await;
        assert_eq!(store.album_labels(group).await.unwrap(), ["Quay"]);
        assert_eq!((on(&store, "Harbour").await.len(), on(&store, "Quay").await.len()), (0, 1));
    }

    /// Two editions that became one, and came apart again: each has its own labels back.
    #[tokio::test]
    async fn labels_follow_a_merge_and_its_undo() {
        let (store, _dir) = store().await;
        let (one, first) = album(&store, "One", None).await;
        let (two, second) = album(&store, "Two", None).await;
        says(&store, one, &["Quay"]).await;
        says(&store, two, &["Quay", "Harbour"]).await;
        let mut tx = store.write().await.unwrap();
        let event = tx.merge(MergeKind::Release, two, one, &Decision::by_hand(&Actor::Scan)).await.unwrap();
        tx.commit().await.unwrap();
        let merged = store.album_labels(first).await.unwrap();
        assert!(merged.contains(&"Quay".to_owned()), "{merged:?}");
        assert_eq!(on(&store, "Quay").await.len(), 1);
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.album_labels(first).await.unwrap(), ["Quay"]);
        assert_eq!(store.album_labels(second).await.unwrap(), ["Quay", "Harbour"]);
        assert_eq!(on(&store, "Quay").await, ["One", "Two"]);
    }
}
