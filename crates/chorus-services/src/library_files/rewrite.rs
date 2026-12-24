//! Writing a file's tags without ever risking the file (docs/design/TAGS-AND-RENAMER.md §Writing a
//! file safely): the change is made in a copy beside it, the copy is checked (the asked fields say
//! what was asked, every other item and picture is as it was, the audio is the same packets), and
//! only then takes the file's name in one step. Whatever fails, the original is untouched.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use chorus_domain::tags::{TagChange, TagField, TagFormat, TagKind};
use chorus_domain::time::UnixMs;
use chorus_store::FileFingerprint;
use serde_json::Value;
use tracing::{debug, warn};

use super::ape::outside_tag;
use super::covers::Cover;
use super::disk::{has_room, may_write, plain};
use super::native::{NativeTags, type_of};
use super::replaced::{one_apart, swapped};
use crate::hearing::Ears;
use crate::library_writes::{self, LibraryWrite};
use crate::rawtags::{RawTagsJson, read_raw};

/// Why a file was left as it was.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteRefusal {
    #[error("the file is gone")]
    Missing,
    #[error("the file changed since: scan the library and look again")]
    Changed,
    /// Its tags can't be read in full, or can't hold the value.
    #[error("{0}")]
    Tags(String),
    /// The copy wasn't what it should be, so it was thrown away.
    #[error("the written copy failed its check ({0}); the file is untouched")]
    Check(String),
    #[error("{0}")]
    Io(String),
}

/// The file as it was looked at: a write goes ahead only over exactly this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub fp: FileFingerprint,
    pub tags: [u8; 32],
}

/// Size and mtime as the scanner stores them.
pub fn fingerprint(path: &Path) -> Result<FileFingerprint, WriteRefusal> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => WriteRefusal::Missing,
        _ => WriteRefusal::Io(plain(&e)),
    })?;
    if !meta.is_file() {
        return Err(WriteRefusal::Io("not a regular file".into()));
    }
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    let mtime = mtime.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    Ok(FileFingerprint { size: meta.len(), mtime: UnixMs(mtime) })
}

/// The raw tags of a file, as the scanner reads them.
pub fn raw_tags(path: &Path) -> Result<RawTagsJson, WriteRefusal> {
    let file = type_of(path).map_err(WriteRefusal::Tags)?;
    read_raw(path, file).map(|r| r.tags).map_err(WriteRefusal::Tags)
}

/// Where the copy of `file` is made by operation `op`: beside it (the rename must stay on one file
/// system), hidden, and not with an audio extension, so no scanner takes it for a song.
pub fn copy_path(file: &Path, op: &str) -> PathBuf {
    let name = file.file_name().map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
    // File systems stop at 255 bytes a name; the start is enough to recognise it by.
    let start: String = name.chars().take(40).collect();
    let mark = &blake3::hash(name.as_bytes()).to_hex()[..16];
    file.with_file_name(format!(".{start}.{mark}.chorus-{op}.tmp"))
}

/// Change `file`'s tags by `changes` (`cover`: the picture one of them puts in). Returns what the file is now.
pub(super) async fn rewrite_tags(
    permit: &LibraryWrite,
    ears: &Ears,
    (file, seen): (&Path, Seen),
    op: &str,
    changes: &[TagChange],
    cover: Option<Arc<Cover>>,
) -> Result<Seen, WriteRefusal> {
    let copy = copy_path(file, op);
    let done = rewrite(permit, ears, (file, seen), &copy, (changes, cover)).await;
    if let Err(why) = &done {
        warn!(file = %file.display(), %why, "tags not written");
        if let Err(e) = tokio::fs::remove_file(&copy).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!(copy = %copy.display(), error = %e, "the unfinished copy can't be removed");
        }
    }
    done
}

async fn rewrite(
    permit: &LibraryWrite,
    ears: &Ears,
    (file, seen): (&Path, Seen),
    copy: &Path,
    (changes, cover): (&[TagChange], Option<Arc<Cover>>),
) -> Result<Seen, WriteRefusal> {
    debug!(stage = "copy", file = %file.display(), "writing tags into a copy");
    let (from, to, what) = (file.to_owned(), copy.to_owned(), changes.to_vec());
    let (written, format) =
        tokio::task::spawn_blocking(move || write_copy(&from, seen, &to, (&what, cover.as_deref())))
            .await
            .map_err(|e| WriteRefusal::Io(format!("the writer task failed: {e}")))??;

    // A file with an APE tag was compared byte for byte already: ffmpeg counts the tag of a Monkey's Audio file among
    // its last packet, and doesn't open every Musepack file.
    if format != TagFormat::Ape {
        debug!(stage = "check", file = %file.display(), "comparing the audio");
        let heard = |e: crate::hearing::HearingError| WriteRefusal::Check(format!("the audio can't be compared: {e}"));
        let (was, is) = (ears.hash(file).await.map_err(heard)?, ears.hash(copy).await.map_err(heard)?);
        if was != is {
            return Err(other_sound());
        }
    }
    // Comparing took a while: someone else may have written the file meanwhile.
    if fingerprint(file)? != seen.fp {
        return Err(WriteRefusal::Changed);
    }
    debug!(stage = "replace", file = %file.display(), "the copy takes the file's name");
    library_writes::replace(permit, copy, file).await.map_err(|e| WriteRefusal::Io(plain(&e)))?;
    Ok(written)
}

fn other_sound() -> WriteRefusal {
    WriteRefusal::Check("the audio is not the same".into())
}

/// Whether `file` can be rewritten: it isn't marked read-only, a copy can be made beside it, and the
/// disk has room for that. Asked for the preview too, so it promises nothing that must fail.
pub(super) fn writable(file: &Path) -> Result<(), WriteRefusal> {
    if !may_write(file) {
        return Err(WriteRefusal::Io("the file is read-only".into()));
    }
    let folder = file.parent().unwrap_or(file);
    if !may_write(folder) {
        return Err(WriteRefusal::Io("chorus may not write in its folder".into()));
    }
    if !has_room(folder, fingerprint(file)?.size) {
        return Err(WriteRefusal::Io("the disk has too little free space for the copy this needs".into()));
    }
    Ok(())
}

/// Steps 1 to 5 of the design: check the file is the one looked at, copy it, change the copy's tags
/// and read them back. Returns the format they are in, too.
fn write_copy(
    file: &Path,
    seen: Seen,
    copy: &Path,
    (changes, cover): (&[TagChange], Option<&Cover>),
) -> Result<(Seen, TagFormat), WriteRefusal> {
    if fingerprint(file)? != seen.fp {
        return Err(WriteRefusal::Changed);
    }
    let before = raw_tags(file)?;
    if before.hash != seen.tags {
        return Err(WriteRefusal::Changed);
    }
    writable(file)?;
    // A disk that fills up meanwhile fails here, with nothing lost.
    std::fs::copy(file, copy).map_err(|e| WriteRefusal::Io(plain(&e)))?;
    keep_owner(file, copy);

    let kind = type_of(copy).map_err(WriteRefusal::Tags)?;
    let mut tags = NativeTags::read(copy, kind).map_err(WriteRefusal::Tags)?;
    for c in changes {
        put(&mut tags, c.field, &c.after, cover).map_err(WriteRefusal::Tags)?;
    }
    tags.save(copy).map_err(WriteRefusal::Tags)?;

    let now = NativeTags::read(copy, kind).map_err(WriteRefusal::Check)?;
    if let Some(c) = changes.iter().find(|c| !same(c.field, &now.get(c.field), &c.after)) {
        return Err(WriteRefusal::Check(format!("{} doesn't read back", c.field)));
    }
    let after = raw_tags(copy)?;
    if others(&before, now.format(), changes)? != others(&after, now.format(), changes)? {
        return Err(WriteRefusal::Check("another tag or a picture would change".into()));
    }
    if now.format() == TagFormat::Ape {
        let rest = |path: &Path| outside_tag(path).map_err(|e| WriteRefusal::Io(plain(&e)));
        if rest(file)? != rest(copy)? {
            return Err(other_sound());
        }
    }
    Ok((Seen { fp: fingerprint(copy)?, tags: after.hash }, now.format()))
}

/// Set `field` to `values`. Of pictures, `cover` is the one that isn't in the file: its only one, or in the
/// place of another.
pub(super) fn put(
    tags: &mut NativeTags,
    field: TagField,
    values: &[String],
    cover: Option<&Cover>,
) -> Result<(), String> {
    match (field, values) {
        (TagField::Cover, [_, ..]) => {
            let cover = cover.ok_or("chorus no longer has the picture to write")?;
            let held = tags.get(field);
            let at = if held.is_empty() && values.len() == 1 { Some(0) } else { one_apart(&held, values) };
            let at =
                at.filter(|at| values[*at] == cover.hash).ok_or("its album shows another cover now: look again")?;
            if held.is_empty() { tags.set_cover(cover) } else { tags.swap_picture(at, cover) }
        }
        _ => tags.set(field, values),
    }
}

/// A server running as root writes into another user's library: the file stays that user's.
pub(super) fn keep_owner(file: &Path, copy: &Path) {
    #[cfg(unix)]
    if let (Ok(was), Ok(is)) = (std::fs::metadata(file), std::fs::metadata(copy)) {
        use std::os::unix::fs::MetadataExt;
        if (was.uid(), was.gid()) != (is.uid(), is.gid())
            && let Err(e) = std::os::unix::fs::chown(copy, Some(was.uid()), Some(was.gid()))
        {
            warn!(file = %file.display(), error = %e, "the rewritten file gets the server's owner");
        }
    }
}

/// Equal values; numbers by what they count ("03" is 3, which is all an MP4 file can say).
pub fn same(field: TagField, a: &[String], b: &[String]) -> bool {
    let number = |v: &String| v.parse::<u32>().ok();
    match field.kind() {
        TagKind::Number => a.iter().map(number).eq(b.iter().map(number)),
        _ => a == b,
    }
}

/// Whether the file holds any picture, in whichever of its tags.
pub(super) fn pictured(raw: &RawTagsJson) -> bool {
    serde_json::from_str::<Value>(&raw.json).is_ok_and(|all| all["pictures"].as_array().is_some_and(|p| !p.is_empty()))
}

/// Everything the raw tags hold besides what `changes` names: each item and each picture, one line each. The
/// version a tag names itself by is left out (an `ID3v2.3` tag is written as 2.4).
pub(super) fn others(raw: &RawTagsJson, format: TagFormat, changes: &[TagChange]) -> Result<Vec<String>, WriteRefusal> {
    let all: Value = serde_json::from_str(&raw.json).map_err(|e| WriteRefusal::Check(e.to_string()))?;
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    // A picture that is put in or taken out; any other stays, in its order.
    let asked: Vec<&str> = changes
        .iter()
        .filter(|c| c.field == TagField::Cover)
        .flat_map(|c| match swapped(c) {
            Some((old, new)) => vec![old, new],
            None => c.before.iter().chain(&c.after).map(String::as_str).collect(),
        })
        .collect();
    let ours = |p: &&Value| p["hash"].as_str().is_some_and(|hash| asked.contains(&hash));
    for (n, p) in list(&all["pictures"]).iter().filter(|p| !ours(p)).enumerate() {
        out.push(format!("picture {n} {p}"));
    }
    for tag in list(&all["tags"]) {
        let name = tag["format"].as_str().unwrap_or_default();
        let main = match format {
            TagFormat::Id3 => name.starts_with("id3v2"),
            TagFormat::Vorbis => name == "vorbis",
            TagFormat::Mp4 => name == "mp4",
            TagFormat::Ape => name == "ape",
        };
        for item in list(&tag["items"]) {
            let key = item["key"].as_str().unwrap_or_default();
            let asked = changes.iter().any(|c| c.field.native(format).is(format, key, item["desc"].as_str()));
            // The same field in another tag of the file (ID3v1, or ID3v2 beside APE) is not ours to change.
            if !(main && asked) {
                out.push(format!("{} {item}", if main { "main" } else { name }));
            }
        }
    }
    out.sort();
    Ok(out)
}
