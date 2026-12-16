//! Who made the song an upload is called after. A video or a SoundCloud upload has one text and a
//! channel, and people write "Artist - Title" and "Title - Artist" alike. What was looked for tells
//! which; without it, the channel's own name, else the commoner "Artist - Title". (Always read that
//! way round until 2026-12-16: "Touch Off - UVERworld" was a song "UVERworld" by "Touch Off".)

use crate::matching::fold;

/// An upload's text as a song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub artist: String,
    pub title: String,
}

/// The text cut at its dashes, never inside brackets: "Push (2019 - Remaster)" is one part.
fn parts(text: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0_i32, 0);
    let mut chars = text.char_indices().peekable();
    let mut before = None;
    while let Some((i, c)) = chars.next() {
        match c {
            '(' | '[' | '【' | '「' => depth += 1,
            ')' | ']' | '】' | '」' => depth -= 1,
            '-' | '–' | '—' if depth == 0 && before == Some(' ') && chars.peek().is_some_and(|(_, n)| *n == ' ') => {
                out.push(text[from..i].trim());
                from = i + c.len_utf8();
            }
            _ => {}
        }
        before = Some(c);
    }
    out.push(text[from..].trim());
    if out.iter().any(|p| p.is_empty()) { vec![text.trim()] } else { out }
}

/// What follows `name` at the start of `part` ("Dean Fujioka (Full Ver.)": "(Full Ver.)"); `None` when
/// the part isn't named so.
fn after<'a>(part: &'a str, name: &str) -> Option<&'a str> {
    let name = fold(name);
    if name.is_empty() {
        return None;
    }
    if fold(part) == name {
        return Some("");
    }
    // The shortest start that folds to the name, at the end of a word.
    part.char_indices().skip(1).map(|(i, _)| part.split_at(i)).find_map(|(start, rest)| {
        let ends = rest.starts_with(|c: char| !c.is_alphanumeric());
        (ends && fold(start) == name).then(|| rest.trim())
    })
}

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (fold(a), fold(b));
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// `text` as the song `title` by `artist` that was looked for; `None` when it doesn't name both.
pub fn as_wanted(text: &str, title: &str, artist: &str) -> Option<Named> {
    let parts = parts(text);
    if parts.len() < 2 {
        return None;
    }
    let (at, rest) = parts.iter().enumerate().find_map(|(i, p)| after(p, artist).map(|rest| (i, rest)))?;
    let others = if at == 0 { &parts[1..] } else { &parts[..at] };
    let mut named = others.join(" - ");
    // "(Full Ver.)" beside the artist says which version the song is.
    if !rest.is_empty() && rest.starts_with(['(', '[', '【']) {
        named = format!("{named} {rest}");
    }
    same(&named, title).then(|| Named { artist: artist.trim().to_owned(), title: named })
}

/// `text` as its uploader wrote it: the part the channel is called is the artist, else the first.
pub fn as_written(text: &str, channel: &[String]) -> Option<Named> {
    let parts = parts(text);
    let [first, .., last] = parts[..] else { return None };
    let own = |p: &str| channel.iter().any(|c| fold(c) == fold(p) && !fold(p).is_empty());
    Some(if own(last) && !own(first) {
        Named { artist: last.to_owned(), title: parts[..parts.len() - 1].join(" - ") }
    } else {
        Named { artist: first.to_owned(), title: parts[1..].join(" - ") }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(text: &str, title: &str, artist: &str) -> Option<(String, String)> {
        as_wanted(text, title, artist).map(|n| (n.artist, n.title))
    }

    /// The owner's list (2026-12-16): all of these were the wrong way round.
    #[test]
    fn what_was_looked_for_says_which_is_the_artist() {
        for (text, title, artist, want) in [
            ("Touch Off - UVERworld [Opening]", "Touch off", "UVERworld", "Touch Off [Opening]"),
            ("The Model - Kraftwerk", "The Model", "Kraftwerk", "The Model"),
            ("Kraftwerk - The Model", "The Model", "Kraftwerk", "The Model"),
            ("18 Gods Gift =3EM31= - 鷺巣詩郎", "Gods Gift =3EM31=", "鷺巣詩郎", "18 Gods Gift =3EM31="),
            (
                "くじら島より - Yoshihisa Hirano - Hunter x Hunter [OST]",
                "くじら島より",
                "Yoshihisa Hirano",
                "くじら島より",
            ),
            ("La Tortura - Judeline", "La Tortura - Spotify Singles", "Judeline", "La Tortura"),
            ("Hammerhead - The Offspring [Cover] - Duct Tape", "Hammerhead", "The Offspring", "Hammerhead [Cover]"),
        ] {
            assert_eq!(wanted(text, title, artist), Some((artist.to_owned(), want.to_owned())), "{text}");
        }
    }

    #[test]
    fn another_song_is_not_made_to_fit() {
        assert_eq!(
            wanted("NPR Music - Nile Rodgers & CHIC: Tiny Desk Concert", "Tiny Desk Concert", "Nile Rodgers & CHIC"),
            None
        );
        assert_eq!(wanted("Push (2019 - Remaster)", "Push", "Dio"), None, "it names nobody");
        assert_eq!(wanted("Evening - Eve", "Dark Night", "Eve"), None);
    }

    #[test]
    fn without_a_wish_the_channel_decides_then_the_custom() {
        let of = |text: &str, channel: &str| as_written(text, &[channel.to_owned()]).map(|n| (n.artist, n.title));
        let pair = |a: &str, t: &str| Some((a.to_owned(), t.to_owned()));
        assert_eq!(of("The Model - Kraftwerk", "Kraftwerk"), pair("Kraftwerk", "The Model"));
        assert_eq!(of("Jethro Tull - Thick As A Brick", "Somebody"), pair("Jethro Tull", "Thick As A Brick"));
        assert_eq!(of("Push (2019 - Remaster)", "Dio"), None);
        assert_eq!(of("- what", "x"), None);
    }
}
