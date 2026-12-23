//! Files put where the rules say, on a small scanned library: what the preview promises, what the disk
//! refuses, a server stopped on the way, and the way back.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use chorus_domain::id::UserId;
use chorus_domain::library_op::{ItemState, OpKind, OpState};
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::path_rules::PathRules;
use chorus_domain::user::UserName;
use chorus_store::testutil::store_with_lib;
use chorus_store::{FileSeen, OpItem, OpRow, Outcome, Store};

use super::disk::may_write;
use super::moves::{apply, plan, undo};
use super::ops::{OpError, recover};
use super::rewrite::copy_path;
use crate::scanner::Scanner;
use crate::testutil::wav;

struct Bench {
    store: Store,
    user: UserId,
    lib: PathBuf,
    _tmp: tempfile::TempDir,
}

const BY_ALBUM: &str = "when always:\n  path {root}/Sorted/{album}/{title}\n";

impl Bench {
    /// A scanned library of songs without tags: a song is called as its file, its album as its folder.
    async fn new(songs: &[&str], others: &[&str]) -> Self {
        let (store, tmp) = store_with_lib().await;
        let lib = tmp.path().join("lib");
        for song in songs {
            wav(&lib.join(song));
        }
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("ana").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let b = Self { store, user, lib, _tmp: tmp };
        for other in others {
            b.put(other, other);
        }
        b.scan().await;
        b
    }

    fn put(&self, path: &str, says: &str) {
        let at = self.lib.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, says).unwrap();
    }

    async fn scan(&self) {
        Scanner::new(self.store.clone(), LibRoot::new(&self.lib).unwrap()).scan().await.unwrap();
    }

    async fn plan(&self, rules: &str) -> (OpRow, Vec<OpItem>) {
        let op = plan(&self.store, self.user, &[], &PathRules::parse(rules).unwrap()).await.unwrap();
        let items = self.store.library_op_items(op.id, None, None, 1000).await.unwrap();
        (op, items)
    }

    async fn done(&self, rules: &str) -> OpRow {
        let (op, _) = self.plan(rules).await;
        apply(&self.store, &op.uuid, &op.plan_hash).await.unwrap()
    }

    async fn undo(&self, uuid: &str) -> Result<OpRow, OpError> {
        undo(&self.store, self.user, uuid).await
    }

    /// Every file on disk but chorus' own playlists.
    fn files(&self) -> Vec<String> {
        let mut all: Vec<String> = walkdir::WalkDir::new(&self.lib)
            .into_iter()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().strip_prefix(&self.lib).unwrap().to_str().unwrap().to_owned())
            .filter(|p| !p.starts_with("Playlists/"))
            .collect();
        all.sort();
        all
    }

    /// Close a folder; `false` for a user no folder is closed to (root).
    fn close(&self, folder: &str) -> bool {
        let at = self.lib.join(folder);
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o555)).unwrap();
        !may_write(&at)
    }

    fn open(&self, folder: &str) {
        std::fs::set_permissions(self.lib.join(folder), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    async fn begin(&self, op: &OpRow) {
        let mut tx = self.store.write().await.unwrap();
        tx.start_library_op(op.id, &op.plan_hash).await.unwrap();
        tx.commit().await.unwrap();
    }
}

fn note_of<'a>(items: &'a [OpItem], path: &str) -> &'a str {
    let item = items.iter().find(|i| i.item.path.as_path().to_str() == Some(path)).unwrap();
    item.item.note.as_deref().unwrap_or_default()
}

/// The pictures above the discs and the scans go with the album; what can't is said beforehand.
#[tokio::test]
async fn an_album_takes_its_own_files_along() {
    let songs = ["Rips/Box/CD1/One.wav", "Rips/Box/CD2/Two.wav", "Rips/Solo/Three.wav"];
    let others = [
        "Rips/Box/cover.jpg",
        "Rips/Box/Scans/back.png",
        "Rips/Solo/cover.jpg",
        "Rips/Solo/Three.en.lrc",
        "Rips/Solo/notes.doc",
    ];
    let b = Bench::new(&songs, &others).await;
    let before = b.files();
    let (op, items) = b
        .plan(
            "when path has \"Box\":\n  path {root}/New/Box/{title}\nwhen always:\n  path {root}/New/{title}/{title}\n",
        )
        .await;
    assert_eq!(note_of(&items, "Rips/Solo/Three.wav"), "stays in the old folder: notes.doc");
    apply(&b.store, &op.uuid, &op.plan_hash).await.unwrap();
    assert_eq!(
        b.files(),
        [
            "Rips/New/Box/One.wav",
            "Rips/New/Box/Scans/back.png",
            "Rips/New/Box/Two.wav",
            "Rips/New/Box/cover.jpg",
            "Rips/New/Three/Three.en.lrc",
            "Rips/New/Three/Three.wav",
            "Rips/New/Three/cover.jpg",
            "Rips/Solo/notes.doc",
        ]
    );
    assert!(!b.lib.join("Rips/Box").exists(), "no empty folders are left");
    b.undo(&op.uuid).await.unwrap();
    assert_eq!(b.files(), before);
    assert!(!b.lib.join("Rips/New").exists());
}

/// What the disk won't let happen is refused in the preview, not met half-way.
#[tokio::test]
async fn the_preview_knows_what_the_disk_refuses() {
    let b = Bench::new(&["In/Al/One.wav", "In/Shut/Two.wav", "In/File/Three.wav"], &["In/Sorted/File"]).await;
    let shut = b.close("In/Shut");
    let (op, items) = b.plan(BY_ALBUM).await;
    b.open("In/Shut");
    assert!(note_of(&items, "In/File/Three.wav").contains("“In/Sorted/File” is a file"), "{items:?}");
    if shut {
        assert!(note_of(&items, "In/Shut/Two.wav").contains("may not write in the folder “In/Shut”"), "{items:?}");
        assert_eq!((op.counts.planned, op.counts.refused), (1, 2));
    }
    let done = apply(&b.store, &op.uuid, &op.plan_hash).await.unwrap();
    assert_eq!((done.counts.done, done.counts.failed), (op.counts.planned, 0));
}

/// "Unknown artist" stands in for a name nobody gave: no folder is made of it.
#[tokio::test]
async fn a_song_without_an_artist_stays() {
    let b = Bench::new(&["In/Al/One.wav", "Loose.wav"], &[]).await;
    let (op, items) = b.plan("when always:\n  path {root}/{filed_under}/{title}\n").await;
    assert_eq!((op.counts.planned, op.counts.refused), (0, 2));
    assert_eq!(note_of(&items, "In/Al/One.wav"), "chorus doesn’t know its artist");
    assert!(note_of(&items, "Loose.wav").contains("lies in no folder"), "{items:?}");
}

/// Stopped after a song was noted as moved and before its lyrics and cover followed.
#[tokio::test]
async fn a_restart_brings_what_goes_with_a_moved_song() {
    let b = Bench::new(&["In/Al/One.wav"], &["In/Al/One.lrc", "In/Al/cover.jpg"]).await;
    let before = b.files();
    let (op, items) = b.plan(BY_ALBUM).await;
    b.begin(&op).await;
    std::fs::create_dir_all(b.lib.join("In/Sorted/Al")).unwrap();
    std::fs::rename(b.lib.join("In/Al/One.wav"), b.lib.join("In/Sorted/Al/One.wav")).unwrap();
    let mut tx = b.store.write().await.unwrap();
    let to = LibPath::existing("In/Sorted/Al/One.wav").unwrap();
    tx.file_moved(items[0].item.dir, items[0].item.file, &to).await.unwrap();
    let now = FileSeen { fp: items[0].item.seen.fp, tags: None };
    tx.library_op_item_done(op.id, items[0].seq, &Outcome::Done(now)).await.unwrap();
    tx.commit().await.unwrap();

    recover(&b.store).await.unwrap();
    assert_eq!(b.files(), ["In/Sorted/Al/One.lrc", "In/Sorted/Al/One.wav", "In/Sorted/Al/cover.jpg"]);
    assert!(!b.lib.join("In/Al").exists());
    assert_eq!(b.store.library_op(&op.uuid).await.unwrap().unwrap().state, OpState::Stopped);
    b.undo(&op.uuid).await.unwrap();
    assert_eq!(b.files(), before);
}

/// Stopped with only a copy made for another disk: it goes, the file stays. With the file gone, a copy is
/// all there is, and is never removed.
#[tokio::test]
async fn a_restart_removes_a_copy_only_while_its_file_is_there() {
    for there in [true, false] {
        let b = Bench::new(&["In/Al/One.wav"], &[]).await;
        let (op, _) = b.plan(BY_ALBUM).await;
        b.begin(&op).await;
        let copy = copy_path(&b.lib.join("In/Sorted/Al/One.wav"), &op.uuid);
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::copy(b.lib.join("In/Al/One.wav"), &copy).unwrap();
        if !there {
            std::fs::remove_file(b.lib.join("In/Al/One.wav")).unwrap();
        }
        recover(&b.store).await.unwrap();
        assert_eq!((copy.exists(), b.files().len()), (!there, 1));
        let failed = b.store.library_op_items(op.id, Some(ItemState::Failed), None, 10).await.unwrap();
        assert_eq!(failed.len(), 1);
    }
}

/// An undo that was cut short is finished by the next one, and only then is the move undone.
#[tokio::test]
async fn half_an_undo_can_be_finished() {
    let b = Bench::new(&["In/A/One.wav", "In/B/Two.wav"], &[]).await;
    let before = b.files();
    let op = b.done(BY_ALBUM).await;
    let half = super::moves::undo_plan(&b.store, b.user, &op.uuid).await.unwrap();
    // The second file is changed after the undo was planned: that one stays.
    let items = b.store.library_op_items(half.id, None, None, 10).await.unwrap();
    let last = std::fs::File::open(b.lib.join(items[1].item.path.as_path())).unwrap();
    last.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    let half = apply(&b.store, &half.uuid, &half.plan_hash).await.unwrap();
    assert_eq!((half.counts.done, half.counts.failed), (1, 1));
    let now = b.store.library_op(&op.uuid).await.unwrap().unwrap();
    assert_eq!(now.undone_by, None, "not all of it is back");

    b.scan().await;
    let rest = b.undo(&op.uuid).await.unwrap();
    assert_eq!((rest.counts.done, rest.counts.failed), (1, 0));
    assert_eq!(b.files(), before);
    let now = b.store.library_op(&op.uuid).await.unwrap().unwrap();
    assert_eq!(now.undone_by.as_deref(), Some(rest.uuid.as_str()));
    assert!(matches!(b.undo(&op.uuid).await, Err(OpError::Refused(_))), "once");
    assert_eq!(b.store.library_ops(OpKind::FileMove, 10).await.unwrap().len(), 3);
}

/// A folder that is closed now: the undo says so and puts nothing back.
#[tokio::test]
async fn an_undo_the_disk_refuses_starts_nothing() {
    let b = Bench::new(&["In/A/One.wav", "In/B/Two.wav"], &["In/B/keep.doc"]).await;
    let op = b.done(BY_ALBUM).await;
    let moved = b.files();
    if b.close("In/B") {
        let refused = b.undo(&op.uuid).await;
        assert!(matches!(&refused, Err(OpError::Refused(why)) if why.contains("nothing was put back")), "{refused:?}");
        assert_eq!(b.files(), moved);
    }
    b.open("In/B");
    assert_eq!(b.undo(&op.uuid).await.unwrap().counts.done, 2);
}

/// A name nobody has on disk may still be a missing song's: said so, not "is there already".
#[tokio::test]
async fn the_place_of_a_missing_song_is_explained() {
    let b = Bench::new(&["In/Sorted/Al/One.wav", "In/Al/Two.wav"], &[]).await;
    std::fs::remove_file(b.lib.join("In/Sorted/Al/One.wav")).unwrap();
    // Longer than the lost one, or the scan would know it for the same file, moved.
    let at = b.lib.join("In/Al/One.wav");
    wav(&at);
    let mut sound = std::fs::read(&at).unwrap();
    sound.resize(sound.len() + 1_600, 0);
    let long = u32::try_from(sound.len()).unwrap();
    sound[4..8].copy_from_slice(&(long - 8).to_le_bytes());
    sound[40..44].copy_from_slice(&(long - 44).to_le_bytes());
    std::fs::write(&at, sound).unwrap();
    b.scan().await;
    let (op, items) = b.plan(BY_ALBUM).await;
    assert_eq!((op.counts.planned, op.counts.refused), (1, 1), "{items:?}");
    assert!(note_of(&items, "In/Al/One.wav").contains("whose file is missing"), "{items:?}");
}
