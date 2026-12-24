//! A song that is part of a longer file [G-060], as a file of its own: cut out once, then kept with the transcodes.

use std::path::{Path, PathBuf};

use chorus_domain::audio::{AudioClass, Codec};
use chorus_domain::cue;
use chorus_store::PlayedPart;
use tokio::process::Command;

use super::{Source, SourceKey, TranscodeError, Transcoder, hit};

/// Have ffmpeg read only `part` of the input named next.
pub(super) fn seek(cmd: &mut Command, PlayedPart { start, end }: PlayedPart) -> &mut Command {
    let from = cue::exact_micros(start);
    cmd.args(["-ss", &format!("{from}us")]);
    if let Some(to) = end.map(cue::exact_micros) {
        cmd.args(["-t", &format!("{}us", to.saturating_sub(from))]);
    }
    cmd
}

impl Transcoder {
    /// `part` of `file`, which is in `codec`, as a FLAC file of its own: nothing is lost, and the next part goes on at
    /// the very next sample. It takes a second or two.
    pub async fn cut(
        &self,
        file: &Path,
        key: SourceKey<'_>,
        codec: Codec,
        part: PlayedPart,
    ) -> Result<PathBuf, TranscodeError> {
        let (start, end) = (part.start.0.to_string(), part.end.map_or_else(String::new, |e| e.0.to_string()));
        let entry = self.entry(key, &["part", &start, &end], "flac");
        let _turn = self.remuxing.take(&entry.to_string_lossy()).await;
        if let Some(done) = hit(entry.clone()) {
            return Ok(done);
        }
        let mut how = vec!["-map_chapters", "-1", "-c:a", "flac"];
        // Decoded, a lossy file has no depth of its own; ffmpeg would take 24 bits, twice as large for nothing.
        if codec.class() == AudioClass::Lossy {
            how.extend(["-sample_fmt", "s16"]);
        }
        self.made(entry, Source::Part(file, part), &how, &["-f", "flac"]).await
    }
}
