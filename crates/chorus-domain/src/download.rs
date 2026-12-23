//! Owning a streamed song (DISCOVERY.md §7): what the file becomes and where it goes. The
//! downloader itself is `chorus_services::downloads`; the names come from [`crate::naming`].

use crate::stream::ProviderId;

/// Where a download goes when nobody chose (owner, 2026-12-14): the library's layout,
/// `<Source>/<Artist>/<Album (year)>/<nn> <title>`, with the disc before the number on an album of
/// several discs.
pub const DEFAULT_PATTERN: &str = "{source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}";

/// The `{source}` of a download: the folder its provider's songs go to. YouTube Music's is the
/// library's `YTMusic/`; the others are named after their service, except Bandcamp's: its free
/// streams are not purchases, and `Bandcamp/` is where the owner's purchases go
/// (`asset::Origin::infer`).
pub const fn source_folder(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::YtMusic => "YTMusic",
        ProviderId::YouTube => "YouTube",
        ProviderId::SoundCloud => "SoundCloud",
        ProviderId::Bandcamp => "Bandcamp Streams",
    }
}

/// The source folder a file lies in, wherever that is in its path.
pub fn source_in(path: &str) -> Option<&'static str> {
    let (folders, _) = path.rsplit_once('/')?;
    folders.split('/').find_map(|f| ProviderId::ALL.iter().map(|p| source_folder(*p)).find(|s| *s == f))
}

/// The `{source}` of an album some songs of which were downloaded already, to `paths`: the folder most of
/// them are in. One album's songs often come from several services, and it still is one folder.
pub fn source_of_album<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    let mut count = [0_usize; ProviderId::ALL.len()];
    for folder in paths.into_iter().filter_map(source_in) {
        for (n, _) in ProviderId::ALL.iter().enumerate().filter(|(_, p)| source_folder(**p) == folder) {
            count[n] += 1;
        }
    }
    // As many in two: the first of them, always the same.
    let most = count.iter().copied().max().filter(|m| *m > 0)?;
    count.iter().zip(ProviderId::ALL).find(|(c, _)| **c == most).map(|(_, p)| source_folder(*p))
}

crate::wire_enum! {
    /// What a downloaded file is made as. Streams are already lossy, so every choice but
    /// `original` may re-encode, which loses a little more and takes the server's time; the
    /// stream is copied as it is whenever it already is the asked-for kind.
    #[derive(Default)]
    pub enum DownloadFormat {
        /// The stream as the provider sends it, never re-encoded: Opus from YouTube (Music), AAC
        /// from SoundCloud, MP3 from Bandcamp. The best quality there is.
        #[default]
        Original = "original",
        /// Opus in Ogg. Re-encoded at 160 kbps when the stream is not Opus.
        Opus = "opus",
        /// AAC in MP4 (`.m4a`), which every Apple device plays. Re-encoded at 256 kbps when the
        /// stream is not AAC.
        M4a = "m4a",
        /// MP3, for old players. Re-encoded at 320 kbps when the stream is not MP3.
        Mp3 = "mp3",
    }
}

/// A codec of a stream or a file, as far as the downloader tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Opus,
    Aac,
    Mp3,
}

impl Kind {
    /// What a provider says it sends, by content type (`audio/webm; codecs=opus`) or by
    /// container name (`webm`, `m4a`). Unknown: `None`, and the caller decides; an unknown type
    /// once fell to AAC, so Opus could be copied into an `.m4a`.
    pub fn of_stream(said: &str) -> Option<Self> {
        let base = said.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        let name = base.strip_prefix("audio/").unwrap_or(&base);
        match name {
            "webm" | "ogg" | "opus" => Some(Self::Opus),
            "mpeg" | "mp3" => Some(Self::Mp3),
            "mp4" | "m4a" | "aac" | "x-m4a" => Some(Self::Aac),
            _ => None,
        }
    }

    /// The file ending its container takes.
    pub const fn ending(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Aac => "m4a",
            Self::Mp3 => "mp3",
        }
    }
}

/// What to do with a stream of `kind` for a file in `format`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Making {
    /// Into its own container, untouched.
    Copy(Kind),
    /// Re-encoded to this kind at this many kbps.
    Encode(Kind, u32),
}

impl Making {
    /// The kind of file that comes out.
    pub const fn kind(self) -> Kind {
        match self {
            Self::Copy(k) | Self::Encode(k, _) => k,
        }
    }
}

impl DownloadFormat {
    /// How a stream of `kind` becomes this format: copied when it already is, else re-encoded.
    pub const fn making(self, kind: Kind) -> Making {
        let (wanted, kbps) = match self {
            Self::Original => return Making::Copy(kind),
            Self::Opus => (Kind::Opus, 160),
            Self::M4a => (Kind::Aac, 256),
            Self::Mp3 => (Kind::Mp3, 320),
        };
        if matches!((wanted, kind), (Kind::Opus, Kind::Opus) | (Kind::Aac, Kind::Aac) | (Kind::Mp3, Kind::Mp3)) {
            Making::Copy(kind)
        } else {
            Making::Encode(wanted, kbps)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::naming::NamePattern;

    #[test]
    fn the_default_pattern_is_a_valid_one() {
        assert!(NamePattern::parse(DEFAULT_PATTERN).is_ok());
    }

    #[test]
    fn an_album_from_two_services_has_one_source() {
        let (music, video) = ("Downloads/YTMusic/A/B/01 C.opus", "Downloads/YouTube/A/B/02 D.opus");
        assert_eq!((source_in(music), source_in(video)), (Some("YTMusic"), Some("YouTube")));
        assert_eq!((source_in("Rips/A/B.flac"), source_in("YTMusic")), (None, None), "a file isn't its folder");
        assert_eq!(source_of_album([music, video, video]), Some("YouTube"));
        assert_eq!(source_of_album([video, music]), Some("YTMusic"), "as many in each");
        assert_eq!(source_of_album(["Rips/A/B.flac"]), None);
    }

    #[test]
    fn a_stream_is_re_encoded_only_when_it_is_not_the_asked_for_kind() {
        assert_eq!(DownloadFormat::Original.making(Kind::Aac), Making::Copy(Kind::Aac));
        assert_eq!(DownloadFormat::Opus.making(Kind::Opus), Making::Copy(Kind::Opus));
        assert_eq!(DownloadFormat::Opus.making(Kind::Aac), Making::Encode(Kind::Opus, 160));
        assert_eq!(DownloadFormat::M4a.making(Kind::Opus), Making::Encode(Kind::Aac, 256));
        assert_eq!(DownloadFormat::Mp3.making(Kind::Mp3).kind().ending(), "mp3");
        assert_eq!(DownloadFormat::default(), DownloadFormat::Original);
        assert_eq!(source_folder(ProviderId::YtMusic), "YTMusic");
    }

    #[test]
    fn a_stream_kind_is_read_from_its_type_or_its_container() {
        assert_eq!(Kind::of_stream("audio/webm; codecs=opus"), Some(Kind::Opus));
        assert_eq!(Kind::of_stream("webm"), Some(Kind::Opus));
        assert_eq!(Kind::of_stream("audio/mpeg"), Some(Kind::Mp3));
        assert_eq!(Kind::of_stream("m4a"), Some(Kind::Aac));
        assert_eq!(Kind::of_stream("audio/flac"), None);
    }
}
