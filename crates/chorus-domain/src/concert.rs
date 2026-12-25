//! Which videos are whole concerts of an artist [G-476]: YouTube's search also gives single songs, tributes,
//! reactions and playlists of an hour.

use crate::matching::fold;
use crate::time::DurationMs;
use crate::title::mentions_live;

/// Shorter is a song or a session of a few, longer a stream that never ends.
const SHORTEST: DurationMs = DurationMs(25 * 60_000);
const LONGEST: DurationMs = DurationMs(5 * 3_600_000);

/// Words that name an evening without saying "live".
const EVENING: &[&str] = &[
    "concert",
    "concerts",
    "concierto",
    "concerto",
    "konzert",
    "koncert",
    "konsert",
    "konser",
    "festival",
    "fest",
    "tour",
    "gira",
    "unplugged",
    "rockpalast",
    "kexp",
    "directo",
    "recital",
];

/// Words of a video that isn't the artist on a stage.
const OTHERS: &[&str] = &[
    "tribute",
    "tributo",
    "reaction",
    "reaccion",
    "reacts",
    "documentary",
    "documental",
    "interview",
    "entrevista",
    "playlist",
    "megamix",
    "dj mix",
    "music of",
    "musica de",
    "karaoke",
    "cover",
    "covers",
    "compilation",
    "recopilacion",
    "podcast",
    "review",
    "tutorial",
    "slowed",
    "instrumental",
    "best of",
    "greatest hits",
    "grandes exitos",
    "full album",
    "album completo",
    "backing track",
];

fn words(text: &str) -> String {
    let folded = fold(text);
    let words: Vec<&str> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    format!(" {} ", words.join(" "))
}

/// Whether the video `title` on `channel`, this long, is a whole concert of `artist`.
pub fn is_concert_of(artist: &str, title: &str, channel: &str, length: DurationMs) -> bool {
    let name = words(artist);
    if name.trim().is_empty() || !(SHORTEST..=LONGEST).contains(&length) {
        return false;
    }
    let (said, by) = (words(title), words(channel));
    if !said.contains(&name) && by != name {
        return false;
    }
    // "Live" and "The Tour" are names of bands too: what the title says besides the name counts.
    let rest = said.replace(&name, " ");
    let has = |list: &[&str]| list.iter().any(|w| rest.contains(&format!(" {w} ")));
    !has(OTHERS) && (has(EVENING) || rest.contains(" live ") || mentions_live(&rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 60;

    fn is(artist: &str, title: &str, channel: &str, minutes: u64) -> bool {
        is_concert_of(artist, title, channel, DurationMs(minutes * 60_000))
    }

    #[test]
    fn a_whole_evening_is_one() {
        for title in [
            "Tin Orchard - Live at Reading 2019 (Full Show)",
            "TIN ORCHARD en concierto, Bilbao 2004",
            "Tin Orchard | Rockpalast 1998",
            "Tin Orchard ao vivo",
            "Tin Orchard: Live in Budapest (Multicam Mix)",
            "Tin Orchard: Lantern Festival, 2012-08-24",
        ] {
            assert!(is("Tin Orchard", title, "somebody", HOUR), "{title}");
        }
        assert!(is("Tin Orchard", "Live in Paris 2020", "Tin Orchard", HOUR), "their own channel needs no name");
    }

    #[test]
    fn a_song_a_tribute_and_another_band_are_none() {
        assert!(!is("Tin Orchard", "Tin Orchard - Marrow (Live at Reading)", "Tin Orchard", 5));
        assert!(!is("Tin Orchard", "Tin Orchard live radio 24/7", "somebody", 11 * HOUR));
        for title in [
            "Tin Orchard Tribute - Live at Reading",
            "Tin Orchard greatest hits live",
            "Tin Orchard - Harbour Lights (Full Album)",
            "Tin Orchards live at Reading",
            "Glass Harbour live at Reading",
            "Glass Harbour performing the music of TIN ORCHARD live in Bonn",
            "First reaction to Tin Orchard live",
        ] {
            assert!(!is("Tin Orchard", title, "somebody", HOUR), "{title}");
        }
    }

    #[test]
    fn a_name_that_is_such_a_word_says_nothing() {
        assert!(!is("Live", "Live - Throwing Copper", "somebody", HOUR));
        assert!(is("Live", "Live - Pinkpop Festival 1995", "somebody", HOUR));
        assert!(!is("", "Live in Paris", "", HOUR));
    }
}
