//! Genre names (METADATA.md MD4, G-245): how a spelling becomes one genre, and how a file's genre
//! field is read. Pure text rules; the curated list lives in the store's `genre` table.

use crate::key::NameKey;
use crate::source::Source;

/// Two spellings with this key are one genre: the name key without its spaces, so "Hip Hop",
/// "hip-hop" and "HipHop" meet, and "R&B" meets "R and B".
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GenreKey(String);

impl GenreKey {
    /// `None` for text with no letter or number in it, or a bare number (an ID3v1 genre code
    /// nobody translated says nothing).
    pub fn new(name: &str) -> Option<Self> {
        let key: String = NameKey::text(name).as_str().chars().filter(|c| *c != ' ').collect();
        (!key.is_empty() && !key.chars().all(|c| c.is_ascii_digit())).then_some(Self(key))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The genres one tag value names: taggers write several as "Rock; Pop" or "Rock / Pop". A "/"
/// or "," without spaces around it is left alone ("Pop/Rock", "Folk, World, & Country" are names
/// of Discogs and iTunes).
pub fn split_genres(value: &str) -> impl Iterator<Item = &str> {
    value.split(';').flat_map(|v| v.split(" / ")).map(str::trim).filter(|v| GenreKey::new(v).is_some())
}

/// Whether what a source calls a genre may be any word: people tag music there with places, moods and names too.
/// Such a word counts only when a source with a list of genres knows it.
pub const fn takes_any_word(source: Source) -> bool {
    matches!(source, Source::LastFm | Source::Bandcamp)
}

/// How much a source's word for a genre counts beside the others'. MusicBrainz's and ListenBrainz's are votes for
/// genres of a list, a file's tag is the owner's own: these count whole. Any word counts by the source's prior.
pub const fn genre_weight(source: Source) -> f64 {
    if takes_any_word(source) { source.prior() } else { 1.0 }
}

crate::wire_enum! {
    /// Who tagged something with a genre (`entity_tag.source`): the sources with a column value of
    /// their own; any other one is [`TagSource::Provider`].
    #[derive(PartialOrd, Ord)]
    pub enum TagSource {
        User = "user",
        MusicBrainz = "musicbrainz",
        ListenBrainz = "listenbrainz",
        FileTag = "file_tag",
        LastFm = "lastfm",
        Discogs = "discogs",
        Bandcamp = "bandcamp",
        Spotify = "spotify",
        Provider = "provider",
    }
}

impl TagSource {
    /// Where a claim's genre is filed. Not a bijection: what the schema has no name for is a
    /// provider's word (the claim itself keeps the exact source).
    pub fn of(source: Source) -> Self {
        Self::parse(source.as_str()).unwrap_or(Self::Provider)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> Option<String> {
        GenreKey::new(s).map(|k| k.as_str().to_owned())
    }

    #[test]
    fn spellings_of_one_genre_share_a_key() {
        assert_eq!(key("Hip Hop"), key("hip-hop"));
        assert_eq!(key("HipHop"), key("hip hop"));
        assert_eq!(key("R&B"), key("r and b"));
        assert_ne!(key("Pop"), key("Synth-Pop"));
        assert_eq!(key("17"), None, "an untranslated ID3v1 code");
        assert_eq!(key(" - "), None);
    }

    #[test]
    fn a_tag_value_names_several_genres_only_with_clear_separators() {
        let got = |v| split_genres(v).collect::<Vec<_>>();
        assert_eq!(got("Rock; Pop ;"), ["Rock", "Pop"]);
        assert_eq!(got("Dubstep / Garage"), ["Dubstep", "Garage"]);
        assert_eq!(got("Pop/Rock"), ["Pop/Rock"]);
        assert_eq!(got("Folk, World, & Country"), ["Folk, World, & Country"]);
    }

    #[test]
    fn every_source_files_its_tags_somewhere() {
        assert_eq!(TagSource::of(Source::FileTag), TagSource::FileTag);
        assert_eq!(TagSource::of(Source::MusicBrainz), TagSource::MusicBrainz);
        assert_eq!(TagSource::of(Source::Catalogue), TagSource::Provider);
    }

    /// Bandcamp's words are the artist's own, Last.fm's anybody's; both stand behind a list of genres.
    #[test]
    fn free_words_count_less_than_genres_of_a_list() {
        let weight = genre_weight;
        assert!(weight(Source::MusicBrainz) >= weight(Source::FileTag));
        assert!(weight(Source::FileTag) > weight(Source::Bandcamp));
        assert!(weight(Source::Bandcamp) > weight(Source::LastFm));
        assert!(!takes_any_word(Source::ListenBrainz), "only its tags that are genres are read");
    }
}
