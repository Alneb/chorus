//! What a disk allows, asked before a file is touched, and the moves on it that can't write over
//! anything (docs/design/TAGS-AND-RENAMER.md §Writing a file safely).

use std::io::{Error, ErrorKind};
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use rustix::fs::{Access, CWD, RenameFlags};
use rustix::io::Errno;

/// Left free on a disk: filling it would stop whatever else writes there, chorus' database first.
const LEFT_FREE: u64 = 16 * 1024 * 1024;

/// Something has this name, whatever it is.
pub(super) fn taken(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Whether `a` and `b` are two spellings of one name, on a disk that tells no capitals apart. Two names
/// of one file (hard links) are not: a rename between them does nothing.
pub(super) fn one_name(a: &Path, b: &Path) -> bool {
    let (Ok(a), Ok(b)) = (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) else { return false };
    (a.dev(), a.ino()) == (b.dev(), b.ino()) && a.nlink() == 1
}

/// Whether this server may write this file, or into this folder.
pub(super) fn may_write(path: &Path) -> bool {
    let how = if path.is_dir() { Access::WRITE_OK | Access::EXEC_OK } else { Access::WRITE_OK };
    rustix::fs::access(path, how).is_ok()
}

/// Whether `bytes` more fit on the disk of `path` with some left. A disk that doesn't say is believed to
/// have room: the copy itself fails then, with nothing lost.
pub(crate) fn has_room(path: &Path, bytes: u64) -> bool {
    match rustix::fs::statvfs(path) {
        Ok(st) if st.f_blocks > 0 => fits(st.f_bavail.saturating_mul(st.f_frsize), bytes),
        _ => true,
    }
}

const fn fits(free: u64, bytes: u64) -> bool {
    bytes.saturating_add(LEFT_FREE) <= free
}

/// `folder`, or the nearest one above it that exists, down to `root`.
pub(super) fn nearest<'a>(root: &Path, folder: &'a Path) -> &'a Path {
    folder.ancestors().take_while(|a| a.starts_with(root)).find(|a| a.metadata().is_ok()).unwrap_or(folder)
}

/// Why nothing can be put into `folder`, which may not exist yet.
pub(super) fn closed(root: &Path, folder: &Path) -> Option<String> {
    let at = nearest(root, folder);
    let name = at.strip_prefix(root).ok().filter(|n| !n.as_os_str().is_empty()).unwrap_or(at).display();
    if at.metadata().is_ok_and(|m| !m.is_dir()) {
        return Some(format!("“{name}” is a file, and would have to be a folder"));
    }
    (!may_write(at)).then(|| format!("chorus may not write in the folder “{name}”"))
}

/// What went wrong, for a person.
pub(super) fn plain(e: &Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => "chorus may not write there".into(),
        ErrorKind::ReadOnlyFilesystem => "the disk can only be read".into(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "the disk is full".into(),
        ErrorKind::AlreadyExists => "a file of that name is there already".into(),
        ErrorKind::NotFound => "the file is gone".into(),
        _ => e.to_string(),
    }
}

/// Give `a` the name `b`, which nothing may have: the kernel refuses in the same step, so a file that
/// appears at the last moment is safe too. A file system that can't promise that is asked first.
pub(crate) fn rename_new(a: &Path, b: &Path) -> std::io::Result<()> {
    if one_name(a, b) {
        return std::fs::rename(a, b);
    }
    match rustix::fs::renameat_with(CWD, a, CWD, b, RenameFlags::NOREPLACE) {
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) if !taken(b) => std::fs::rename(a, b),
        other => other.map_err(Error::from),
    }
}

fn hash(path: &Path) -> std::io::Result<blake3::Hash> {
    let mut h = blake3::Hasher::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut h)?;
    Ok(h.finalize())
}

/// Whether two files are the same to the last byte.
pub(crate) fn is_same(a: &Path, b: &Path) -> std::io::Result<bool> {
    Ok(std::fs::metadata(a)?.len() == std::fs::metadata(b)?.len() && hash(a)? == hash(b)?)
}

/// Make a new name in the folder of `path` last through a power cut.
pub(crate) fn keep_name(path: &Path) -> std::io::Result<()> {
    path.parent().map_or(Ok(()), |dir| std::fs::File::open(dir)?.sync_all())
}

/// Copy `from` as the new file `to`, sharing its space where the disk can. Whether it does.
pub(crate) fn copy_sharing(from: &Path, to: &Path) -> std::io::Result<bool> {
    let source = std::fs::File::open(from)?;
    let meta = source.metadata()?;
    let copy = std::fs::File::create(to)?;
    // Another disk, or one that can't.
    let shares = rustix::fs::ioctl_ficlone(&copy, &source).is_ok();
    if !shares {
        if to.parent().is_some_and(|folder| !has_room(folder, meta.len())) {
            return Err(ErrorKind::StorageFull.into());
        }
        std::io::copy(&mut &source, &mut &copy)?;
    }
    copy.set_modified(meta.modified()?)?;
    Ok(shares)
}

/// To another disk: copied (as `copy` until it is whole), read back and compared, and its name made
/// lasting before the old one goes.
pub(super) fn across(from: &Path, copy: &Path, to: &Path) -> std::io::Result<()> {
    let meta = std::fs::metadata(from)?;
    if let Some(folder) = copy.parent()
        && !has_room(folder, meta.len())
    {
        return Err(ErrorKind::StorageFull.into());
    }
    std::fs::copy(from, copy)?;
    super::rewrite::keep_owner(from, copy);
    let file = std::fs::File::open(copy)?;
    file.set_modified(meta.modified()?)?;
    file.sync_all()?;
    if hash(from)? != hash(copy)? {
        return Err(Error::other("the copy is not the same"));
    }
    rename_new(copy, to)?;
    keep_name(to)?;
    std::fs::remove_file(from)
}

/// End a move to another disk that was stopped between its last two steps: both files are there, the
/// same to the last byte, and the old one goes. Whether it was so.
pub(super) fn end_across(from: &Path, to: &Path) -> std::io::Result<bool> {
    let (a, b) = (std::fs::symlink_metadata(from)?, std::fs::symlink_metadata(to)?);
    if !a.is_file() || !b.is_file() || a.dev() == b.dev() || a.len() != b.len() || hash(from)? != hash(to)? {
        return Ok(false);
    }
    keep_name(to)?;
    std::fs::remove_file(from)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rename_never_writes_over_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|n| dir.path().join(n));
        std::fs::write(&a, "mine").unwrap();
        std::fs::write(&b, "theirs").unwrap();
        assert_eq!(rename_new(&a, &b).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "theirs");
        rename_new(&a, &c).unwrap();
        assert!(!taken(&a) && std::fs::read_to_string(&c).unwrap() == "mine");
        // Two names of one file: renaming one to the other would do nothing and say it was done.
        std::fs::hard_link(&c, &a).unwrap();
        assert!(!one_name(&a, &c) && rename_new(&a, &c).is_err());
    }

    #[test]
    fn what_a_disk_takes_is_known_before() {
        assert!(!fits(LEFT_FREE, 1) && fits(LEFT_FREE + 1, 1) && !fits(u64::MAX - 1, u64::MAX));
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_room(dir.path(), u64::MAX));
        std::fs::write(dir.path().join("file"), "x").unwrap();
        let new = dir.path().join("new/deeper");
        assert_eq!((nearest(dir.path(), &new), closed(dir.path(), &new)), (dir.path(), None));
        let why = closed(dir.path(), &dir.path().join("file/deeper")).unwrap();
        assert!(why.contains("“file” is a file"), "{why}");
    }

    /// The copy is on the same disk here; what matters is the end: one file, the same bytes and time.
    #[test]
    fn a_file_goes_to_another_disk_whole() {
        let dir = tempfile::tempdir().unwrap();
        let [from, copy, to] = ["from", "copy", "to"].map(|n| dir.path().join(n));
        std::fs::write(&from, "sound").unwrap();
        let time = std::fs::metadata(&from).unwrap().modified().unwrap();
        across(&from, &copy, &to).unwrap();
        assert!(!taken(&from) && !taken(&copy));
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "sound");
        assert_eq!(std::fs::metadata(&to).unwrap().modified().unwrap(), time);
        // Something there already: nothing goes.
        std::fs::write(&from, "other").unwrap();
        assert!(across(&from, &copy, &to).is_err() && taken(&from));
        assert!(!end_across(&from, &to).unwrap() && taken(&from), "not on another disk, and not the same");
    }
}
