//! Plan, apply, undo and recovery on a small scanned library.

use std::path::{Path, PathBuf};

use chorus_domain::id::UserId;
use chorus_domain::library_op::{ItemChange, ItemState, OpKind, OpState};
use chorus_domain::path::LibRoot;
use chorus_domain::path_rules::PathRules;
use chorus_domain::settings::{LibraryWrites, ServerSettingsPatch};
use chorus_domain::split::NamePart;
use chorus_domain::tags::{TagField, TagSet};
use chorus_domain::user::UserName;
use chorus_store::testutil::store_with_lib;
use chorus_store::{Actor, Edit, FileScope, ListScope, Store, TrackOrder, TrackRow};
use lofty::picture::PictureType;

use super::covers::{Cover, Shelf};
use super::native::{NativeTags, type_of};
use super::ops::{Fill, OpError, USUAL, apply, plan, recover, undo, way_back};
use super::rewrite::copy_path;
use super::table::held;
use super::tests::{KINDS, png, song};
use crate::art::ArtCache;
use crate::hearing::Ears;
use crate::scanner::Scanner;
use crate::scans::Scans;
use crate::services::Services;

struct Bench {
    store: Store,
    user: UserId,
    file: PathBuf,
    root: PathBuf,
    ears: Ears,
    art: ArtCache,
    _tmp: tempfile::TempDir,
}

impl Bench {
    /// One FLAC in a scanned library; `None` without ffmpeg.
    async fn new() -> Option<Self> {
        let (store, tmp) = store_with_lib().await;
        let root = tmp.path().join("lib");
        std::fs::create_dir_all(root.join("Burial/Untrue")).unwrap();
        let file = song(&root.join("Burial/Untrue"), KINDS[0])?;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("ana").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let art = ArtCache::new(tmp.path().join("art"), 1 << 24).unwrap();
        let b = Self { store, user, file, root, ears: Ears::default(), art, _tmp: tmp };
        b.scan().await;
        Some(b)
    }

    const fn shelf(&self) -> Shelf<'_> {
        Shelf { store: &self.store, art: &self.art }
    }

    /// Another song of the album, in the library too.
    async fn second_song(&self) -> PathBuf {
        let two = self.root.join("Burial/Untrue/two.flac");
        std::fs::copy(&self.file, &two).unwrap();
        let mut tags = NativeTags::read(&two, type_of(&two).unwrap()).unwrap();
        tags.set(TagField::Title, &["Other".to_owned()]).unwrap();
        tags.save(&two).unwrap();
        self.scan().await;
        two
    }

    async fn scan(&self) {
        Scanner::new(self.store.clone(), LibRoot::new(&self.root).unwrap()).scan().await.unwrap();
    }

    async fn song(&self) -> TrackRow {
        self.store.tracks_page(10, 0).await.unwrap().remove(0)
    }

    async fn album(&self) -> FileScope {
        FileScope::Group(self.store.edition(self.song().await.album_id).await.unwrap().unwrap().group)
    }

    async fn edit(&self, edit: Edit) {
        let mut tx = self.store.write().await.unwrap();
        tx.edit(&edit, &Actor::User(self.user)).await.unwrap();
        tx.commit().await.unwrap();
    }

    fn held(&self, field: TagField) -> Vec<String> {
        NativeTags::read(&self.file, type_of(&self.file).unwrap()).unwrap().get(field)
    }

    /// The song renamed by hand, and the plan to write that.
    async fn renamed(&self, title: &str) -> chorus_store::OpRow {
        self.edit(Edit::RenameRecording(self.song().await.recording, title.to_owned())).await;
        plan(self.shelf(), self.user, &[self.album().await], &Fill::Library(vec![TagField::Title])).await.unwrap()
    }
}

fn entries(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[tokio::test]
async fn what_the_library_says_is_previewed_written_and_taken_back() {
    let Some(b) = Bench::new().await else { return };
    let was = std::fs::read(&b.file).unwrap();
    let song = b.song().await;
    b.edit(Edit::RenameRecording(song.recording, "Archangel".into())).await;
    b.edit(Edit::RenameRelease(song.album_id, "Untrue (2007)".into())).await;
    let group = b.store.edition(song.album_id).await.unwrap().unwrap().group;
    let by = NamePart { name: "William Bevan".into(), join: String::new() };
    b.edit(Edit::GroupArtists(group, vec![by])).await;

    let p = plan(b.shelf(), b.user, &[b.album().await], &Fill::Library(USUAL.to_vec())).await.unwrap();
    assert_eq!((p.state, p.counts.planned), (OpState::Planned, 1));
    assert_eq!(std::fs::read(&b.file).unwrap(), was, "a preview writes nothing");
    let item = b.store.library_op_items(p.id, None, None, 10).await.unwrap().remove(0).item;
    let ItemChange::Tags { changes } = item.change else { panic!("a change of tags") };
    let title = changes.iter().find(|c| c.field == TagField::Title).unwrap();
    assert_eq!(
        (title.before.as_slice(), title.after.as_slice()),
        (&["Old".to_owned()][..], &["Archangel".to_owned()][..])
    );
    assert!(changes.iter().all(|c| c.field != TagField::Artist), "already as the library says: {changes:?}");

    assert!(apply(b.shelf(), &b.ears, &p.uuid, "another plan").await.is_err(), "only the plan that was seen");
    let done = apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap();
    assert_eq!((done.state, done.counts.done, done.counts.failed), (OpState::Done, 1, 0));
    assert_eq!(b.held(TagField::Title), ["Archangel"]);
    assert_eq!(b.held(TagField::Album), ["Untrue (2007)"]);
    assert_eq!(b.held(TagField::AlbumArtist), ["William Bevan"]);
    assert!(apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.is_err(), "once");

    // The scan finds the same song, and nothing is left to write.
    b.scan().await;
    let after = b.song().await;
    assert_eq!((after.recording, after.album_id, after.title.as_str()), (song.recording, song.album_id, "Archangel"));
    let again = plan(b.shelf(), b.user, &[b.album().await], &Fill::Library(USUAL.to_vec())).await.unwrap();
    assert_eq!((again.counts.planned, again.counts.unchanged), (0, 1));

    let back = undo(b.shelf(), &b.ears, b.user, &p.uuid).await.unwrap();
    assert_eq!((back.counts.done, back.undoes.as_deref()), (1, Some(p.uuid.as_str())));
    assert_eq!(b.held(TagField::Title), ["Old"]);
    assert_eq!(b.held(TagField::AlbumArtist), Vec::<String>::new());
    assert!(undo(b.shelf(), &b.ears, b.user, &p.uuid).await.is_err(), "once");
    b.scan().await;
    let last = b.song().await;
    assert_eq!((last.recording, last.album_id, last.title.as_str()), (song.recording, song.album_id, "Old"));
    assert_eq!(b.store.counts().await.unwrap().recordings, 1, "still one song");
    assert_eq!(b.store.library_ops(OpKind::TagWrite, 10).await.unwrap().len(), 2, "previews aren't history");
}

#[tokio::test]
async fn a_file_changed_since_is_neither_written_nor_taken_back() {
    let Some(b) = Bench::new().await else { return };
    let (first, second) = (b.renamed("One").await, b.renamed("Two").await);
    apply(b.shelf(), &b.ears, &first.uuid, &first.plan_hash).await.unwrap();
    let late = apply(b.shelf(), &b.ears, &second.uuid, &second.plan_hash).await.unwrap();
    assert_eq!((late.counts.done, late.counts.failed), (0, 1));
    assert_eq!(b.held(TagField::Title), ["One"]);

    let third = b.renamed("Three").await;
    apply(b.shelf(), &b.ears, &third.uuid, &third.plan_hash).await.unwrap();
    assert!(matches!(undo(b.shelf(), &b.ears, b.user, &first.uuid).await, Err(OpError::Refused(_))));
    assert_eq!(b.held(TagField::Title), ["Three"]);
}

/// Taking back one write leaves the tags in another order: the write before it goes back all the same.
#[tokio::test]
async fn several_writes_are_taken_back_one_after_the_other() {
    let Some(b) = Bench::new().await else { return };
    let mut done = Vec::new();
    for (field, value) in [(TagField::Title, "One"), (TagField::Album, "Two"), (TagField::Title, "Three")] {
        let typed = Fill::Typed(vec![TagSet { field, values: vec![value.to_owned()] }]);
        let p = plan(b.shelf(), b.user, &[b.album().await], &typed).await.unwrap();
        assert_eq!(apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap().counts.done, 1);
        done.push(p.uuid);
        b.scan().await;
    }
    for uuid in done.iter().rev() {
        assert_eq!(undo(b.shelf(), &b.ears, b.user, uuid).await.unwrap().counts.done, 1);
        b.scan().await;
    }
    assert_eq!((b.held(TagField::Title), b.held(TagField::Album)), (vec!["Old".to_owned()], vec![]), "it had no album");
}

/// "Unknown artist" is what chorus shows for a file that names none: it is no artist to write into it.
#[tokio::test]
async fn a_name_that_stands_in_is_never_written() {
    let Some(b) = Bench::new().await else { return };
    let mut tags = NativeTags::read(&b.file, type_of(&b.file).unwrap()).unwrap();
    tags.set(TagField::Artist, &[]).unwrap();
    tags.save(&b.file).unwrap();
    b.scan().await;
    let p = plan(b.shelf(), b.user, &[b.album().await], &Fill::Library(USUAL.to_vec())).await.unwrap();
    apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap();
    assert_eq!((b.held(TagField::Artist), b.held(TagField::AlbumArtist)), (Vec::<String>::new(), Vec::<String>::new()));
}

/// An undo that met a file it couldn't write is finished by the next one.
#[tokio::test]
async fn half_an_undo_can_be_finished() {
    let Some(b) = Bench::new().await else { return };
    let two = b.second_song().await;
    let typed = Fill::Typed(vec![TagSet { field: TagField::Genre, values: vec!["Dub".into()] }]);
    let p = plan(b.shelf(), b.user, &[FileScope::Everything], &typed).await.unwrap();
    assert_eq!(apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap().counts.done, 2);
    let half = way_back(&b.store, b.user, &p.uuid, None).await.unwrap();
    // One is touched after the undo was planned.
    let touch = |ahead| {
        let at = std::time::SystemTime::now() + std::time::Duration::from_secs(ahead);
        std::fs::File::open(&two).unwrap().set_modified(at).unwrap();
    };
    touch(5);
    let half = apply(b.shelf(), &b.ears, &half.uuid, &half.plan_hash).await.unwrap();
    assert_eq!((half.counts.done, half.counts.failed), (1, 1));
    assert_eq!(b.store.library_op(&p.uuid).await.unwrap().unwrap().undone_by, None, "not all of it");
    let rest = undo(b.shelf(), &b.ears, b.user, &p.uuid).await.unwrap();
    assert_eq!((rest.counts.done, rest.counts.failed), (1, 0));
    for file in [&b.file, &two] {
        assert_eq!(NativeTags::read(file, type_of(file).unwrap()).unwrap().get(TagField::Genre), Vec::<String>::new());
    }
    let whole = b.store.library_op(&p.uuid).await.unwrap().unwrap().undone_by;
    assert_eq!(whole.as_deref(), Some(rest.uuid.as_str()));
    assert!(undo(b.shelf(), &b.ears, b.user, &p.uuid).await.is_err(), "once");
}

/// Some files of a write go back, the others keep what was written, and can go back later.
#[tokio::test]
async fn some_files_of_a_write_are_taken_back() {
    let Some(b) = Bench::new().await else { return };
    let two = b.second_song().await;
    let genre = |file: &Path| NativeTags::read(file, type_of(file).unwrap()).unwrap().get(TagField::Genre);
    let typed = Fill::Typed(vec![TagSet { field: TagField::Genre, values: vec!["Dub".into()] }]);
    let p = plan(b.shelf(), b.user, &[FileScope::Everything], &typed).await.unwrap();
    let op = apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap();
    let items = b.store.library_op_items(op.id, None, None, 10).await.unwrap();
    let second = items.iter().find(|i| i.item.path.as_path().ends_with("two.flac")).unwrap();

    let only = [second.seq];
    let some = way_back(&b.store, b.user, &p.uuid, Some(&only)).await.unwrap();
    assert_eq!(apply(b.shelf(), &b.ears, &some.uuid, &some.plan_hash).await.unwrap().counts.done, 1);
    assert_eq!((genre(&b.file), genre(&two)), (vec!["Dub".to_owned()], vec![]));
    assert_eq!(b.store.library_op(&p.uuid).await.unwrap().unwrap().undone_by, None, "not all of it");
    assert!(way_back(&b.store, b.user, &p.uuid, Some(&only)).await.is_err(), "once");
    assert!(way_back(&b.store, b.user, &p.uuid, Some(&[99])).await.is_err(), "no such file");

    let rest = undo(b.shelf(), &b.ears, b.user, &p.uuid).await.unwrap();
    assert_eq!((rest.counts.done, genre(&b.file)), (1, vec![]));
    let whole = b.store.library_op(&p.uuid).await.unwrap().unwrap().undone_by;
    assert_eq!(whole.as_deref(), Some(rest.uuid.as_str()));
}

#[tokio::test]
async fn a_read_only_library_is_never_written() {
    let Some(b) = Bench::new().await else { return };
    let p = b.renamed("New").await;
    let patch = ServerSettingsPatch { library_writes: Some(LibraryWrites::ReadOnly), ..Default::default() };
    let mut tx = b.store.write().await.unwrap();
    tx.set_server_settings(patch, &Actor::User(b.user)).await.unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await, Err(OpError::ReadOnly)));
    assert_eq!(b.held(TagField::Title), ["Old"]);
}

/// Stopped after the file took its name and before the log said so, and once before it was touched.
#[tokio::test]
async fn a_restart_finds_out_what_was_done() {
    for written in [true, false] {
        let Some(b) = Bench::new().await else { return };
        let p = b.renamed("New").await;
        let mut tx = b.store.write().await.unwrap();
        tx.start_library_op(p.id, &p.plan_hash).await.unwrap();
        tx.commit().await.unwrap();
        if written {
            let mut tags = NativeTags::read(&b.file, type_of(&b.file).unwrap()).unwrap();
            tags.set(TagField::Title, &["New".to_owned()]).unwrap();
            tags.save(&b.file).unwrap();
        }
        std::fs::write(copy_path(&b.file, &p.uuid), b"half").unwrap();

        recover(&b.store).await.unwrap();
        let op = b.store.library_op(&p.uuid).await.unwrap().unwrap();
        assert_eq!((op.state, op.counts.done == 1, op.counts.planned), (OpState::Stopped, written, 0));
        assert_eq!(entries(b.file.parent().unwrap()), 1, "no copy is left");
        let failed = b.store.library_op_items(p.id, Some(ItemState::Failed), None, 10).await.unwrap();
        assert_eq!(failed.len(), usize::from(!written));
        if written {
            undo(b.shelf(), &b.ears, b.user, &p.uuid).await.unwrap();
        }
        assert_eq!(b.held(TagField::Title), ["Old"]);
    }
}

#[tokio::test]
async fn the_server_writes_in_the_background_and_scans_after() {
    let Some(b) = Bench::new().await else { return };
    let song = b.song().await;
    let p = b.renamed("New").await;
    let scans = Scans::with_ears(b.store.clone(), b.ears.clone());
    let begun = scans.write_tags(&b.art, &p.uuid, &p.plan_hash).await.unwrap();
    assert_eq!(begun.state, OpState::Running);
    let shown = async || loop {
        let now = b.song().await;
        if now.title != song.title {
            return now;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    let now = tokio::time::timeout(std::time::Duration::from_secs(20), shown()).await.expect("written and scanned");
    assert_eq!((now.title.as_str(), now.recording), ("New", song.recording));
    assert_eq!(b.held(TagField::Title), ["New"]);
}

/// Each file gets what was typed for it, and one nobody typed for isn't part of the write.
#[tokio::test]
async fn each_file_gets_its_own_values() {
    let Some(b) = Bench::new().await else { return };
    let two = b.second_song().await;
    let all = [FileScope::Everything];
    let titles = async || {
        let rows = held(&b.store, &all, &[TagField::Title, TagField::Genre]).await.unwrap();
        rows.into_iter().map(|r| (r.file, r.tags[0].values.join("; "))).collect::<Vec<_>>()
    };
    let was = titles().await;
    let id = |title: &str| was.iter().find(|(_, t)| t == title).unwrap().0;
    let set = |title: &str| vec![TagSet { field: TagField::Title, values: vec![title.to_owned()] }];

    let one = Fill::Each([(id("Other"), set("Second"))].into());
    let p = plan(b.shelf(), b.user, &all, &one).await.unwrap();
    assert_eq!((p.counts.planned, p.counts.unchanged), (1, 0));
    let both = Fill::Each([(id("Other"), set("Second")), (id("Old"), set("First"))].into());
    let p = plan(b.shelf(), b.user, &all, &both).await.unwrap();
    assert_eq!(apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap().counts.done, 2);
    assert_eq!(b.held(TagField::Title), ["First"]);
    assert_eq!(NativeTags::read(&two, type_of(&two).unwrap()).unwrap().get(TagField::Title), ["Second"]);

    let nobody = Fill::Each([(-1, set("Lost"))].into());
    assert!(matches!(plan(b.shelf(), b.user, &all, &nobody).await, Err(OpError::Refused(_))));
}

/// The album's cover goes into the file that has no picture, is never put over another, and comes out again.
#[tokio::test]
async fn a_cover_is_written_only_where_there_is_none() {
    let Some(b) = Bench::new().await else { return };
    let two = b.second_song().await;
    let pictures = || NativeTags::read(&two, type_of(&two).unwrap()).unwrap().get(TagField::Cover);
    let mut tags = NativeTags::read(&two, type_of(&two).unwrap()).unwrap();
    tags.set(TagField::Cover, &[]).unwrap();
    tags.save(&two).unwrap();
    b.scan().await;
    assert_eq!(pictures(), [""; 0]);

    let fill = Fill::Library(vec![TagField::Cover]);
    let p = plan(b.shelf(), b.user, &[b.album().await], &fill).await.unwrap();
    assert_eq!((p.counts.planned, p.counts.unchanged), (1, 1), "the other has its own");
    let done = apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap();
    assert_eq!((done.counts.done, done.counts.failed), (1, 0));
    assert_eq!(pictures(), b.held(TagField::Cover));
    b.scan().await;
    assert_eq!(undo(b.shelf(), &b.ears, b.user, &p.uuid).await.unwrap().counts.done, 1);
    assert_eq!(pictures(), [""; 0]);
    assert_eq!(b.held(TagField::Cover).len(), 1, "the other keeps its own");

    let typed = Fill::Typed(vec![TagSet { field: TagField::Cover, values: vec!["0".repeat(64)] }]);
    assert!(matches!(plan(b.shelf(), b.user, &[b.album().await], &typed).await, Err(OpError::Refused(_))));
}

/// Asked for, the album's cover takes the place of another picture; the old one is kept and goes back.
#[tokio::test]
async fn a_cover_takes_the_place_of_another_only_when_asked() {
    let Some(b) = Bench::new().await else { return };
    let two = b.second_song().await;
    let mut other = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(8, 8).write_to(&mut other, image::ImageFormat::Png).unwrap();
    let mut tags = NativeTags::read(&two, type_of(&two).unwrap()).unwrap();
    tags.set_cover(&Cover::of(other.into_inner()).unwrap()).unwrap();
    tags.save(&two).unwrap();
    b.scan().await;
    let of = |path: &Path| NativeTags::read(path, type_of(path).unwrap()).unwrap().get(TagField::Cover);
    let pictures = || [of(&b.file), of(&two)];
    let was = pictures();
    assert_ne!(was[0], was[1]);

    let keeps = Fill::Library(vec![TagField::Cover]);
    assert_eq!(plan(b.shelf(), b.user, &[b.album().await], &keeps).await.unwrap().counts.planned, 0);
    let fill = Fill::Replacing(vec![TagField::Cover]);
    let write = async || {
        let p = plan(b.shelf(), b.user, &[b.album().await], &fill).await.unwrap();
        assert_eq!((p.counts.planned, p.counts.unchanged), (1, 1), "one has the album's already");
        assert_eq!(pictures(), was, "only looked at");
        let done = apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap();
        assert_eq!((done.counts.done, done.counts.failed), (1, 0));
        b.scan().await;
        let now = pictures();
        assert_eq!(now[0], now[1]);
        p.uuid
    };
    let first = write().await;
    assert_eq!(undo(b.shelf(), &b.ears, b.user, &first).await.unwrap().counts.done, 1);
    assert_eq!(pictures(), was);
    b.scan().await;

    // Without the old picture nothing is written.
    let second = write().await;
    std::fs::remove_dir_all(b.art.dir().join("replaced")).unwrap();
    let now = pictures();
    let back = undo(b.shelf(), &b.ears, b.user, &second).await.unwrap();
    assert_eq!((back.counts.done, back.counts.failed), (0, 1));
    assert_eq!(pictures(), now);
}

/// Several pictures and none says it is the front: the file is left alone, and the preview says why.
#[tokio::test]
async fn a_cover_replaces_nothing_when_no_picture_is_the_front() {
    let Some(b) = Bench::new().await else { return };
    let two = b.second_song().await;
    let mut tags = NativeTags::read(&two, type_of(&two).unwrap()).unwrap();
    tags.set(TagField::Cover, &[]).unwrap();
    for shade in [1, 2] {
        tags.add_picture(&Cover::of(png(shade)).unwrap(), PictureType::CoverBack).unwrap();
    }
    tags.save(&two).unwrap();
    b.scan().await;
    let fill = Fill::Replacing(vec![TagField::Cover]);
    let p = plan(b.shelf(), b.user, &[b.album().await], &fill).await.unwrap();
    assert_eq!((p.counts.planned, p.counts.unchanged, p.counts.refused), (0, 1, 1));
    let left = b.store.library_op_items(p.id, Some(ItemState::Refused), None, 9).await.unwrap();
    assert!(left[0].item.note.as_ref().unwrap().contains("front"), "{left:?}");
}

/// `chorusd tags`: files named by where they lie, written and waited for.
#[tokio::test]
async fn files_are_named_by_their_place_from_the_shell() {
    let Some(b) = Bench::new().await else { return };
    let two = b.second_song().await;
    let tags = Services::new(&b.store).tag_writes();
    let mood = Fill::Typed(vec![TagSet { field: TagField::Mood, values: vec!["Night".into()] }]);
    let plan = async |paths: &[PathBuf]| tags.plan_under(&b.art, b.user, paths, &mood).await;

    assert_eq!(plan(&[b.root.join("Burial"), two.clone()]).await.unwrap().counts.planned, 2, "each file once");
    let nowhere = plan(&[two.clone(), b.root.join("Buri")]).await;
    assert!(matches!(nowhere, Err(OpError::Refused(why)) if why.contains("Buri")), "a folder's whole name");

    let p = plan(std::slice::from_ref(&two)).await.unwrap();
    assert_eq!(tags.write(&b.art, &b.ears, &p.uuid).await.unwrap().counts.done, 1);
    let held = async || {
        let held = tags.held_under(std::slice::from_ref(&b.root), &[TagField::Mood]).await.unwrap();
        held.into_iter().filter(|h| !h.tags.is_empty()).map(|h| h.path).collect::<Vec<_>>()
    };
    assert_eq!(held().await.iter().map(|p| b.root.join(p.as_path())).collect::<Vec<_>>(), [two]);

    let back = tags.plan_back(b.user, &p.uuid, None).await.unwrap();
    assert_eq!(tags.write(&b.art, &b.ears, &back.uuid).await.unwrap().undoes.as_deref(), Some(p.uuid.as_str()));
    assert_eq!(held().await.len(), 0);
}

#[tokio::test]
async fn a_file_of_several_songs_is_never_written_to() {
    let Some(b) = Bench::new().await else { return };
    let sheet = b.file.with_extension("cue");
    let name = b.file.file_name().unwrap().to_string_lossy().into_owned();
    let says = format!(
        "FILE \"{name}\" WAVE\nTRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\n\
         TRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 00:00:05\n"
    );
    let fill = Fill::Typed(vec![TagSet { field: TagField::Title, values: vec!["Other".into()] }]);
    // Planned while it was one song; then the sheet comes.
    let old = plan(b.shelf(), b.user, &[FileScope::Everything], &fill).await.unwrap();
    std::fs::write(&sheet, says).unwrap();
    b.scan().await;
    assert_eq!(b.store.tracks_page(10, 0).await.unwrap().len(), 2, "divided");
    let was = std::fs::read(&b.file).unwrap();

    let op = apply(b.shelf(), &b.ears, &old.uuid, &old.plan_hash).await.unwrap();
    assert_eq!((op.counts.done, op.counts.failed), (0, 1));
    let new = plan(b.shelf(), b.user, &[FileScope::Everything], &fill).await.unwrap();
    let [item] = b.store.library_op_items(new.id, None, None, 10).await.unwrap().try_into().unwrap();
    assert_eq!(item.item.state, ItemState::Refused);
    assert!(item.item.note.unwrap().contains("several songs"));
    let [row] = held(&b.store, &[FileScope::Everything], &[TagField::Title]).await.unwrap().try_into().unwrap();
    assert!(row.note.unwrap().contains("several songs"), "nor offered in the table");
    assert!(std::fs::read(&b.file).unwrap() == was, "untouched");
}

/// The same song in two libraries [G-041]: new tags and a new place in one leave the other's file as it is.
#[tokio::test]
async fn what_is_done_in_one_library_leaves_the_file_of_another() {
    let Some(b) = Bench::new().await else { return };
    let theirs = b.root.with_file_name("bens");
    std::fs::create_dir_all(theirs.join("Burial")).unwrap();
    let same = theirs.join("Burial/one.flac");
    std::fs::copy(&b.file, &same).unwrap();
    let was = std::fs::read(&same).unwrap();
    let library = b.store.add_library("Ben's").await.unwrap();
    let mut tx = b.store.write().await.unwrap();
    tx.add_dir_of(Some(library), theirs.to_str().unwrap(), "Ben").await.unwrap();
    let ben = tx.create_user(&UserName::parse("ben").unwrap(), false).await.unwrap();
    assert!(tx.use_library(ben, library).await.unwrap());
    tx.commit().await.unwrap();
    let both = async || {
        b.scan().await;
        Scanner::new(b.store.clone(), LibRoot::new(&theirs).unwrap()).scan().await.unwrap();
    };
    both().await;

    let ann = b.store.asker(b.user).await.unwrap();
    assert!(ann.is_some(), "there are two libraries now");
    chorus_store::within(ann, async {
        let p = b.renamed("Archangel").await;
        assert_eq!(p.counts.planned, 1, "her file alone");
        assert_eq!(apply(b.shelf(), &b.ears, &p.uuid, &p.plan_hash).await.unwrap().counts.done, 1);
    })
    .await;
    // A written file is moved once it was read again; `{root}` is the folder at the top, "Burial".
    both().await;
    chorus_store::within(ann, async {
        let rules = PathRules::parse("when always:\n  path {root}/Sorted/{title}\n").unwrap();
        let p = super::moves::plan(&b.store, b.user, &[], &rules).await.unwrap();
        assert_eq!(p.counts.planned, 1);
        assert_eq!(super::moves::apply(&b.store, &p.uuid, &p.plan_hash).await.unwrap().counts.done, 1);
    })
    .await;
    assert!(!b.file.exists() && b.root.join("Burial/Sorted/Archangel.flac").exists());
    assert_eq!(std::fs::read(&same).unwrap(), was);

    // Another song, so that her folder isn't empty afterwards, as a disk that isn't there.
    let sorted = b.root.join("Burial/Sorted/Archangel.flac");
    let two = b.root.join("Burial/Sorted/two.flac");
    std::fs::copy(&sorted, &two).unwrap();
    let mut tags = NativeTags::read(&two, type_of(&two).unwrap()).unwrap();
    tags.set(TagField::Title, &["Other".to_owned()]).unwrap();
    tags.save(&two).unwrap();
    both().await;
    let has = async |user| {
        let asker = b.store.asker(user).await.unwrap();
        chorus_store::within(asker, async {
            let n = b.store.tracks_page(10, 0).await.unwrap().len();
            for order in [TrackOrder::Newest, TrackOrder::ByTitle, TrackOrder::ByArtist] {
                assert_eq!(b.store.tracks_ordered(order, 10, 0).await.unwrap().len(), n, "{order:?}");
            }
            assert_eq!(b.store.tracks_after(0, 10).await.unwrap().items.len(), n);
            assert_eq!(b.store.song_facts(&ListScope::default()).await.unwrap().len(), n);
            n
        })
        .await
    };
    // The song they share is on an album of hers and one of his: each is told of their own.
    assert_eq!((has(b.user).await, has(ben).await), (2, 1));

    // Hers goes for good; his is still his song.
    std::fs::remove_file(&sorted).unwrap();
    both().await;
    assert_eq!((has(b.user).await, has(ben).await), (1, 1));
    assert_eq!(std::fs::read(&same).unwrap(), was);
}
