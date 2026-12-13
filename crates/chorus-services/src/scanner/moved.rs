//! Files moved outside chorus [G-195] (docs/design/FINGERPRINTS.md §Moved files). A file at a new
//! path is one the index lost when its size and tags are the same, or, retagged on the way, when
//! its audio is. It then keeps its row, and with it its copy's public id, its place in edits and
//! its tag history, instead of becoming missing plus new.

use std::path::Path;

use chorus_store::{NewLocalFile, VanishedFile};
use tracing::{info, warn};

use crate::hearing::Ears;

/// Two readings of one file's length differ by less than this, whatever its tags.
const LENGTH_SLACK_MS: u64 = 100;

/// The files a walk didn't find, until each is found again.
#[derive(Debug, Default)]
pub(super) struct Lost {
    files: Vec<VanishedFile>,
}

impl Lost {
    pub(super) const fn new(files: Vec<VanishedFile>) -> Self {
        Self { files }
    }

    /// The lost file that `new` (at `abs`) is, taken out of the lost.
    pub(super) async fn find(&mut self, new: &NewLocalFile, abs: &Path, ears: &Ears) -> Option<VanishedFile> {
        let at = match self.same_file(new) {
            Some(at) => at,
            None => self.same_audio(new, abs, ears).await?,
        };
        let found = self.files.swap_remove(at);
        info!(stage = "read", from = found.path, to = ?new.path, "a file was moved: its row goes with it");
        Some(found)
    }

    /// Same size and tags. Among several (one file copied around), the one with the same name.
    fn same_file(&self, new: &NewLocalFile) -> Option<usize> {
        let tags = &new.raw_tags.as_ref()?.hash[..];
        let same = |f: &VanishedFile| f.size == new.size && f.tags_hash.as_deref() == Some(tags);
        let name = new.path.as_path().file_name();
        let named = |f: &VanishedFile| Path::new(&f.path).file_name() == name;
        self.files.iter().position(|f| same(f) && named(f)).or_else(|| self.files.iter().position(same))
    }

    /// Same audio. The new file is only read whole when a lost one has its length.
    async fn same_audio(&self, new: &NewLocalFile, abs: &Path, ears: &Ears) -> Option<usize> {
        let length = new.duration?.0;
        let near = |f: &VanishedFile| f.duration_ms.is_some_and(|d| d.abs_diff(length) <= LENGTH_SLACK_MS);
        if !self.files.iter().any(|f| f.audio_hash.is_some() && near(f)) {
            return None;
        }
        match ears.hash(abs).await {
            Ok(hash) => self.files.iter().position(|f| near(f) && f.audio_hash.as_deref() == Some(&hash[..])),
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
