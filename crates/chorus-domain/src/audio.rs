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
        Tta = "tta",
        /// Uncompressed PCM inside a video container (Blu-ray LPCM).
        Pcm = "pcm",
        /// Dolby TrueHD (Blu-ray, lossless).
        TrueHd = "truehd",
        /// DTS-HD Master Audio (Blu-ray, lossless).
        DtsHdMa = "dts_hd_ma",
        /// Direct Stream Digital (DSF/DFF, SACD rips).
        Dsd = "dsd",
        WmaLossless = "wma_lossless",
        Mp3 = "mp3",
        Mp2 = "mp2",
        Aac = "aac",
        Opus = "opus",
        Vorbis = "vorbis",
        /// Musepack.
        Mpc = "mpc",
        Wma = "wma",
        /// Dolby Digital.
        Ac3 = "ac3",
        /// Dolby Digital Plus.
        Eac3 = "eac3",
        /// DTS core (lossy).
        Dts = "dts",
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
    /// A provider's codec string ("opus", "mp4a.40.2", "mp3").
    pub fn of_stream(s: &str) -> Option<Self> {
        match s.split('.').next()? {
            "mp4a" | "aac" => Some(Self::Aac),
            known => Self::parse(known),
        }
    }

    /// Exhaustive on purpose: a new codec must be classified before chorus compiles.
    pub const fn class(self) -> AudioClass {
        match self {
            // The same list as the schema's generated `copy.lossless` and `copy.pick_rank`.
            Self::Flac
            | Self::Alac
            | Self::Wav
            | Self::Aiff
            | Self::WavPack
            | Self::Ape
            | Self::Tta
            | Self::Pcm
            | Self::TrueHd
            | Self::DtsHdMa
            | Self::Dsd
            | Self::WmaLossless => AudioClass::Lossless,
            Self::Mp3
            | Self::Mp2
            | Self::Aac
            | Self::Opus
            | Self::Vorbis
            | Self::Mpc
            | Self::Wma
            | Self::Ac3
            | Self::Eac3
            | Self::Dts
            | Self::Other => AudioClass::Lossy,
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
