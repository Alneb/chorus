//! Files moved outside chorus [G-195] (docs/design/FINGERPRINTS.md §Moved files). A file at a new
//! path is one the index lost when its size and tags are the same, or, retagged on the way, when
//! its audio is. It then keeps its row, and with it its copy's public id, its place in edits and
//! its tag history, instead of becoming missing plus new.

use std::path::{Path, PathBuf};

use chorus_store::{NewLocalFile, VanishedFile};
use tracing::{info, warn};

use crate::hearing::Ears;

/// Two readings of one file's length differ by less than this, whatever its tags.
const LENGTH_SLACK_MS: u64 = 100;

/// The files a walk didn't find, until each is found again; and the other library directories' files [G-336],
/// each of which counts as lost only when it is no longer at its place on the disk.
#[derive(Debug, Default)]
pub(super) struct Lost {
    files: Vec<Missing>,
}

#[derive(Debug)]
struct Missing {
    file: VanishedFile,
    /// Where a file of another directory was, which this walk says nothing about.
    elsewhere: Option<PathBuf>,
}

impl Missing {
    /// Asked last: it looks at the disk. A place that can't be looked at isn't an empty one.
    fn is_gone(&self) -> bool {
        self.elsewhere.as_ref().is_none_or(|at| matches!(at.try_exists(), Ok(false)))
    }
}

impl Lost {
    pub(super) fn new(files: Vec<VanishedFile>) -> Self {
        Self { files: files.into_iter().map(|file| Missing { file, elsewhere: None }).collect() }
    }

    /// Also the indexed files of the library directory at `root`. An empty one is a disk that isn't
    /// mounted: nothing was moved out of it.
    pub(super) fn or_from(&mut self, root: &Path, files: Vec<VanishedFile>) {
        if std::fs::read_dir(root).is_ok_and(|mut d| d.next().is_some()) {
            let there = |file: VanishedFile| Missing { elsewhere: Some(root.join(&file.path)), file };
            self.files.extend(files.into_iter().map(there));
        }
    }

    /// The lost file that `new` (at `abs`) is, taken out of the lost.
    pub(super) async fn find(&mut self, new: &NewLocalFile, abs: &Path, ears: &Ears) -> Option<VanishedFile> {
        let at = match self.same_file(new) {
            Some(at) => at,
            None => self.same_audio(new, abs, ears).await?,
        };
        // In order: this directory's own come first.
        let found = self.files.remove(at).file;
        info!(stage = "read", from = found.path, to = ?new.path, "a file was moved: its row goes with it");
        Some(found)
    }

    /// Same size and tags. Among several (one file copied around), the one with the same name.
    fn same_file(&self, new: &NewLocalFile) -> Option<usize> {
        let tags = &new.raw_tags.as_ref()?.hash[..];
        let same = |f: &Missing| f.file.size == new.size && f.file.tags_hash.as_deref() == Some(tags) && f.is_gone();
        let name = new.path.as_path().file_name();
        let named = |f: &Missing| Path::new(&f.file.path).file_name() == name;
        self.files.iter().position(|f| named(f) && same(f)).or_else(|| self.files.iter().position(same))
    }

    /// Same audio. The new file is only read whole when a lost one has its length.
    async fn same_audio(&self, new: &NewLocalFile, abs: &Path, ears: &Ears) -> Option<usize> {
        let length = new.duration?.0;
        let near = |f: &Missing| f.file.duration_ms.is_some_and(|d| d.abs_diff(length) <= LENGTH_SLACK_MS);
        if !self.files.iter().any(|f| f.file.audio_hash.is_some() && near(f) && f.is_gone()) {
            return None;
        }
        match ears.hash(abs).await {
            Ok(hash) => self
                .files
                .iter()
                .position(|f| near(f) && f.file.audio_hash.as_deref() == Some(&hash[..]) && f.is_gone()),
            Err(e) => {
                warn!(stage = "read", error = %e, "can't tell whether a file was moved; it counts as new");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_store::RawTagsJson;
    use chorus_store::testutil::file;

    use super::*;

    fn lost(n: i64, path: &str, tags: u8) -> VanishedFile {
        VanishedFile {
            file: n,
            path: path.into(),
            size: 1000,
            duration_ms: Some(200_000),
            tags_hash: Some(vec![tags; 32]),
            audio_hash: None,
        }
    }

    #[tokio::test]
    async fn a_moved_file_is_found_by_size_and_tags_and_only_once() {
        let mut new = file("Sync/New/1.opus", "Archangel", 1, Codec::Opus);
        new.raw_tags = Some(RawTagsJson { json: "{}".into(), hash: [7; 32] });
        let mut all = Lost::new(vec![
            lost(1, "Sync/Old/other.opus", 7),
            lost(2, "Sync/Old/1.opus", 7),
            lost(3, "Sync/Old/3.opus", 8),
        ]);
        let (abs, ears) = (Path::new("/nonexistent"), Ears::default());
        assert_eq!(all.find(&new, abs, &ears).await.map(|f| f.file), Some(2), "the same name first");
        assert_eq!(all.find(&new, abs, &ears).await.map(|f| f.file), Some(1));
        assert_eq!(all.find(&new, abs, &ears).await, None, "other tags, and no audio checksum to compare");
    }
}
