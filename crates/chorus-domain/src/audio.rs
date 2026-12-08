//! Codecs, and the "never re-encode lossy" rule as a type.
//!
//! The owner's rule (settled in coldstore): Opus copies for `Sync/` are made **only** from
//! lossless sources; anything already lossy is copied verbatim, never transcoded again, because
//! every lossy-to-lossy generation loses quality for nothing.
//!
//! [`LosslessFile`] can only be obtained from [`AudioFile::lossless`], which checks the codec.
//! The encoder (in chorus-services) takes a `LosslessFile`, so feeding it an MP3 does not
//! compile. Streaming transcodes for clients are a different thing (temporary, cached, never
//! written into the library) and do not go through this type.

use serde::{Deserialize, Serialize};

use crate::path::LibPath;

crate::wire_enum! {
    /// An audio codec as identified by the scanner. Wire names are stored in the database.
    pub enum Codec {
        Flac = "flac",
        Alac = "alac",
        Wav = "wav",
        Aiff = "aiff",
        WavPack = "wavpack",
        Ape = "ape",
        Mp3 = "mp3",
        Aac = "aac",
        Opus = "opus",
        Vorbis = "vorbis",
        /// Recognised as audio, codec unknown. Treated as lossy (the safe side: never re-encoded).
        Other = "other",
    }
}

/// Whether a codec keeps all of the original signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioClass {
    Lossless,
    Lossy,
}

impl Codec {
    /// Exhaustive on purpose: a new codec must be classified before chorus compiles.
    pub const fn class(self) -> AudioClass {
        match self {
            Self::Flac | Self::Alac | Self::Wav | Self::Aiff | Self::WavPack | Self::Ape => AudioClass::Lossless,
            Self::Mp3 | Self::Aac | Self::Opus | Self::Vorbis | Self::Other => AudioClass::Lossy,
        }
    }
}

/// An audio file in the library, with its codec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AudioFile {
    pub path: LibPath,
    pub codec: Codec,
}

/// Proof that a file is lossless. The only input the Opus encoder accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LosslessFile(AudioFile);

impl AudioFile {
    /// `Some` only for lossless codecs.
    pub fn lossless(self) -> Option<LosslessFile> {
        match self.codec.class() {
            AudioClass::Lossless => Some(LosslessFile(self)),
            AudioClass::Lossy => None,
        }
    }
}

impl LosslessFile {
    pub fn file(&self) -> &AudioFile {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lossless_files_become_lossless_file() {
        let flac = AudioFile { path: LibPath::existing("ORIGINALS/a.flac").unwrap(), codec: Codec::Flac };
        let mp3 = AudioFile { path: LibPath::existing("Sync/a.mp3").unwrap(), codec: Codec::Mp3 };
        assert!(flac.lossless().is_some());
        assert!(mp3.lossless().is_none());
        assert_eq!(Codec::Other.class(), AudioClass::Lossy);
    }
}
