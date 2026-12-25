//! An album's title as it is compared and looked for (METADATA.md §6.4): without what sources write differently or not
//! at all, a release's format and that it is a soundtrack.

use crate::normal::{RecordingVersion, Title, fold};

/// Behind a title some shops print the format, which MusicBrainz keeps as the release's type.
const FORMATS: [&str; 6] = [" - Single", " (Single)", " - EP", " (EP)", " [EP]", " EP"];

/// What an album of a film's or a game's music calls itself, folded: one of these words, …
const SOUNDTRACK: [&str; 4] = ["soundtrack", "soundtracks", "ost", "score"];
/// … or one of these with what it is the music of, …
const MUSIC: [&str; 2] = ["music", "songs"];
const OF: [&str; 8] = ["picture", "film", "movie", "series", "show", "game", "videogame", "anime"];
/// … and nothing but these beside them.
#[rustfmt::skip]
const BESIDE: [&str; 17] = [
    "original", "official", "motion", "tv", "television", "video", "from", "the", "of", "to", "and", "a", "an", "by",
    "inspired", "album", "complete",
];

/// Whether a word, folded, is one a soundtrack may call itself with.
fn is_said(word: &str) -> bool {
    [&SOUNDTRACK[..], &MUSIC, &OF, &BESIDE].iter().any(|of| of.contains(&word))
}

/// Whether all of a text says that this is a soundtrack: "Original Motion Picture Soundtrack", "OST", "Music from the
/// Film".
fn says_soundtrack(text: &str) -> bool {
    let folded = fold(text);
    let words: Vec<&str> = folded.split(' ').filter(|w| !w.is_empty()).collect();
    let any = |of: &[&str]| words.iter().any(|w| of.contains(w));
    (any(&SOUNDTRACK) || any(&MUSIC) && any(&OF)) && words.iter().all(|w| is_said(w))
}

/// The film's or the game's name of a soundtrack's title; `None` when it doesn't say so, or is nothing else.
fn film_of(title: &str) -> Option<&str> {
    let title = title.trim_end();
    let named = |name: &str| name.chars().any(char::is_alphanumeric);
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some((name, inside)) = title.strip_suffix(close).and_then(|t| t.rsplit_once(open)) {
            return (named(name) && says_soundtrack(inside)).then(|| name.trim_end());
        }
    }
    for between in [" - ", ": "] {
        if let Some((name, behind)) = title.rsplit_once(between)
            && named(name)
            && says_soundtrack(behind)
        {
            return Some(name.trim_end());
        }
    }
    // Nothing stands between them: from its "original" on, or the last word alone.
    let (name, last) = title.rsplit_once(' ')?;
    if !["soundtrack", "ost"].contains(&fold(last).as_str()) {
        return None;
    }
    let original = title.to_ascii_lowercase().rfind(" original ").filter(|at| says_soundtrack(&title[*at..]));
    let name = original.map_or(name, |at| &title[..at]).trim_end();
    // "The Original Soundtrack" is a name.
    fold(name).split(' ').any(|w| !w.is_empty() && !is_said(w)).then_some(name)
}

fn without_format(title: &str) -> &str {
    let t = title.trim_end();
    let shorter = FORMATS.iter().find_map(|tail| {
        let at = t.len().checked_sub(tail.len())?;
        (at > 0 && t.is_char_boundary(at) && t[at..].eq_ignore_ascii_case(tail)).then(|| &t[..at])
    });
    shorter.unwrap_or(t)
}

/// Whether two titles name one edition: the same words, the format aside. "Four" isn't "Four (Deluxe Edition)" here.
pub fn same_edition(a: &str, b: &str) -> bool {
    let ours = fold(without_format(a));
    !ours.is_empty() && ours == fold(without_format(b))
}

/// An album title as compared: without the format some shops print after it ("Four - Single", "Four EP"), and without
/// the words that tell a soundtrack, which every source writes its own way.
pub fn album_title(title: &str) -> Title {
    let whole = Title::parse(without_format(title));
    // A concert's soundtrack stays a concert.
    let film = film_of(whole.core()).filter(|_| whole.version() == RecordingVersion::Original).map(Title::parse);
    film.unwrap_or(whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_format_is_cut_from_an_album_title() {
        for (title, core) in [
            ("Four - Single", "Four"),
            ("Four EP", "Four"),
            ("EP", "EP"),
            ("Every Single", "Every Single"),
            ("Sleep", "Sleep"),
        ] {
            assert_eq!(album_title(title).core(), core);
        }
    }

    #[test]
    fn an_edition_is_called_by_all_its_words() {
        assert!(
            same_edition("Four", "FOUR - Single") && same_edition("Four (Deluxe Edition)", "Four (deluxe edition)")
        );
        assert!(
            !same_edition("Four", "Four (Deluxe Edition)") && !same_edition("", "") && !same_edition("Four", "Five")
        );
    }

    #[test]
    fn a_soundtrack_is_called_like_its_film_however_it_says_so() {
        for title in [
            "Paper Harbour",
            "Paper Harbour (Original Motion Picture Soundtrack)",
            "Paper Harbour: Original Motion Picture Soundtrack",
            "Paper Harbour - Original Soundtrack",
            "Paper Harbour (Music from the Motion Picture)",
            "Paper Harbour: Music From and Inspired by the Film",
            "Paper Harbour [Official Video Game Soundtrack]",
            "Paper Harbour (Original Score) [Deluxe Edition]",
            "Paper Harbour Original Soundtrack",
            "Paper Harbour OST",
            "Paper Harbour Soundtrack",
        ] {
            assert_eq!(album_title(title).core(), "Paper Harbour", "{title}");
        }
    }

    #[test]
    fn a_name_with_such_a_word_stays_a_name() {
        for title in [
            "The Original Soundtrack",
            "Soundtrack",
            "Original Motion Picture Soundtrack",
            "Music for the Film Paper Harbour",
            "Paper Harbour (Soundtrack to a Summer)",
            "Paper Harbour: The Songs",
            "The Score",
            "Lost",
        ] {
            assert_eq!(album_title(title).core(), title);
        }
    }
}
