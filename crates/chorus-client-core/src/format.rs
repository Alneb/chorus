//! Text every client shows the same way: credits as printed, durations, name sort keys.

use chorus_wire::catalog::CreditPartDto;
use chorus_wire::library::{SongArtistDto, TrackDto};

/// A display credit as printed ("Burial feat. Four Tet").
pub fn credit(parts: &[CreditPartDto]) -> String {
    parts.iter().flat_map(|p| [p.credited_as.as_str(), p.join.as_str()]).collect()
}

/// Everybody a credit names, each once and by their main name, the main artist first.
pub fn credited(parts: &[CreditPartDto]) -> Vec<SongArtistDto> {
    let mut all: Vec<SongArtistDto> = Vec::with_capacity(parts.len());
    for p in parts {
        if all.iter().all(|a| a.id != p.artist) {
            all.push(SongArtistDto { id: p.artist, name: p.name.clone() });
        }
    }
    all
}

/// Everybody credited on a song the server named, as [`credited`].
pub fn artists_of(t: &TrackDto) -> Vec<SongArtistDto> {
    if !t.artists.is_empty() {
        return t.artists.clone();
    }
    t.artist_id.map(|id| SongArtistDto { id, name: t.artist.clone() }).into_iter().collect()
}

/// `m:ss`, or `h:mm:ss` past an hour.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "1 album", "3 albums" (English: `word` + s).
pub fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// Key for sorting names case-insensitively ("The" is kept: the server's sort name decides that).
pub fn sort_key(s: &str) -> String {
    s.to_lowercase()
}

/// With a capital letter first.
pub fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    #[test]
    fn clocks() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(83_999), "1:23");
        assert_eq!(clock(3_723_000), "1:02:03");
    }

    #[test]
    fn plurals() {
        assert_eq!(plural(0, "album"), "0 albums");
        assert_eq!(plural(1, "album"), "1 album");
        assert_eq!(plural(2, "track"), "2 tracks");
    }

    #[test]
    fn credits_join_as_printed() {
        let part = |name: &str, join: &str| CreditPartDto {
            artist: Uid::from_u128(1),
            name: name.into(),
            credited_as: name.into(),
            join: join.into(),
        };
        assert_eq!(credit(&[part("Burial", " feat. "), part("Four Tet", "")]), "Burial feat. Four Tet");
        assert_eq!(credit(&[]), "");
        assert!(sort_key("Ólafur") > sort_key("burial"));
    }
}
