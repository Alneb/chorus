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

/// `text` as its uploader wrote it: the part the channel (or the artist looked for) is called is the
/// artist, else the one that isn't the title looked for, else the first. `wanted`: title and artist.
pub fn as_written(text: &str, channel: &[String], wanted: Option<(&str, &str)>) -> Option<Named> {
    let parts = parts(text);
    let [first, .., last] = parts[..] else { return None };
    let is = |name: &str, p: &str| fold(name) == fold(p) && !fold(p).is_empty();
    let own = |p: &str| channel.iter().any(|c| is(c, p)) || wanted.is_some_and(|(_, artist)| is(artist, p));
    let song = |p: &str| wanted.is_some_and(|(title, _)| is(title, p));
    let turned = if own(first) || own(last) { own(last) && !own(first) } else { song(first) && !song(last) };
    Some(if turned {
        Named { artist: last.to_owned(), title: parts[..parts.len() - 1].join(" - ") }
    } else {
        Named { artist: first.to_owned(), title: parts[1..].join(" - ") }
    })
}

/// `text` was cut at a dash inside its brackets once ("Push (2019" and "Remaster)"): whole again, it
/// names only the song, so the artist is the one it was looked for by, if it is that song.
pub fn cut_apart(text: &str, title: &str, artist: &str) -> Option<Named> {
    let text = text.trim();
    (parts(text).len() == 1 && same(text, title) && !artist.trim().is_empty())
        .then(|| Named { artist: artist.trim().to_owned(), title: text.to_owned() })
}

/// A bracket is open or closed without its other half.
pub fn unbalanced(text: &str) -> bool {
    let mut open = Vec::new();
    for c in text.chars() {
        match c {
            '(' => open.push(')'),
            '[' => open.push(']'),
            '【' => open.push('】'),
            ')' | ']' | '】' if open.pop() != Some(c) => return true,
            _ => {}
        }
    }
    !open.is_empty()
}

/// Words that say what an upload is, not what the song is…
const UPLOAD: [&str; 16] = [
    "official",
    "video",
    "videoclip",
    "clip",
    "audio",
    "lyric",
    "lyrics",
    "visualizer",
    "visualiser",
    "mv",
    "m/v",
    "pv",
    "hd",
    "hq",
    "4k",
    "uhd",
];
/// …and those that only go along with them.
const BESIDE: [&str; 5] = ["music", "with", "1080p", "720p", "full"];

/// "Official Music Video", "HD", "Lyrics": all of it is about the upload. "Live Video", "Full Ver."
/// and "HD Remaster" say something of the song too.
fn about_upload(words: &str) -> bool {
    let words = words.to_lowercase();
    let mut any = false;
    for w in words.split_whitespace() {
        let w = w.trim_matches(|c: char| c.is_ascii_punctuation());
        any |= UPLOAD.contains(&w);
        if !(w.is_empty() || UPLOAD.contains(&w) || BESIDE.contains(&w)) {
            return false;
        }
    }
    any
}

/// `title` without what only tells of the upload: "(Official Video)", "[Lyrics]", "| Official Audio".
/// Outside brackets it must say "official", at the end; a title that is nothing else stays.
pub fn without_noise(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut rest = title;
    while let Some(from) = rest.find(['(', '[', '【']) {
        let shut = match rest[from..].chars().next() {
            Some('[') => ']',
            Some('【') => '】',
            _ => ')',
        };
        let Some(to) = rest[from..].find(shut).map(|i| from + i) else { break };
        let inside = rest[from..to].trim_start_matches(['(', '[', '【']);
        let next = to + shut.len_utf8();
        if about_upload(inside) {
            out.push_str(rest[..from].trim_end());
            if !rest[next..].starts_with(' ') && !rest[next..].is_empty() {
                out.push(' ');
            }
        } else {
            out.push_str(&rest[..next]);
        }
        rest = &rest[next..];
    }
    out.push_str(rest);
    let low = out.to_lowercase();
    // Lower case may be longer than the text in some scripts; then the end is left alone.
    if low.len() == out.len()
        && let Some(at) = low.rfind("official ")
        && out.is_char_boundary(at)
        && low[..at].ends_with([' ', '|'])
        && about_upload(&low[at..])
    {
        out.truncate(at);
    }
    let clean = out.trim().trim_end_matches(['|', '-', '–', '—', '/']).trim();
    if clean.is_empty() || clean.len() == title.trim().len() { title.trim().to_owned() } else { clean.to_owned() }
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
        let of = |text: &str, channel: &str| as_written(text, &[channel.to_owned()], None).map(|n| (n.artist, n.title));
        let pair = |a: &str, t: &str| Some((a.to_owned(), t.to_owned()));
        assert_eq!(of("The Model - Kraftwerk", "Kraftwerk"), pair("Kraftwerk", "The Model"));
        assert_eq!(of("Jethro Tull - Thick As A Brick", "Somebody"), pair("Jethro Tull", "Thick As A Brick"));
        assert_eq!(of("Push (2019 - Remaster)", "Dio"), None);
        assert_eq!(of("- what", "x"), None);
    }

    #[test]
    fn a_wish_it_does_not_quite_name_still_tells_the_artist_from_the_song() {
        let of = |text: &str, title: &str, artist: &str| {
            as_written(text, &[], Some((title, artist))).map(|n| (n.artist, n.title))
        };
        let pair = |a: &str, t: &str| Some((a.to_owned(), t.to_owned()));
        assert_eq!(
            of("Tubular Bells Pt. 1 (101 Edit) - Mike Oldfield", "Tubular Bells, Pt. I", "Mike Oldfield"),
            pair("Mike Oldfield", "Tubular Bells Pt. 1 (101 Edit)")
        );
        assert_eq!(
            of("Nighttime - Europa Universalis 4", "Nighttime", "Andreas Waldetoft"),
            pair("Europa Universalis 4", "Nighttime")
        );
        assert_eq!(of("Dio - Push", "Nothing alike", "Nobody"), pair("Dio", "Push"));
    }

    #[test]
    fn a_text_cut_inside_its_brackets_is_whole_again() {
        assert!(unbalanced("Push (2019") && unbalanced("Remaster)") && !unbalanced("Push (2019 - Remaster) [Live]"));
        assert_eq!(
            cut_apart("Push (2019 - Remaster)", "Push", "Dio"),
            Some(Named { artist: "Dio".into(), title: "Push (2019 - Remaster)".into() })
        );
        assert_eq!(cut_apart("Push (2019 - Remaster)", "Holy Diver", "Dio"), None);
    }

    #[test]
    fn what_only_tells_of_the_upload_goes() {
        for (title, clean) in [
            ("Song (Official Video)", "Song"),
            ("Song (Official Music Video)", "Song"),
            ("Song [Official Audio] (Live)", "Song (Live)"),
            ("Song (OFFICIAL MUSIC VIDEO)", "Song"),
            ("Song (Lyrics)", "Song"),
            ("Song [HD] [Official Lyric Video]", "Song"),
            ("Song (Official M/V)", "Song"),
            ("Song | Official Video", "Song"),
            ("Song Official Music Video", "Song"),
            // The song's own words stay.
            ("Song (Live Video)", "Song (Live Video)"),
            ("Song (HD Remaster)", "Song (HD Remaster)"),
            ("Song (Full Ver.)", "Song (Full Ver.)"),
            ("Song (Acoustic)", "Song (Acoustic)"),
            ("There Is No Food on My Burzum Music Video", "There Is No Food on My Burzum Music Video"),
            ("Lyrics", "Lyrics"),
            ("(Official Video)", "(Official Video)"),
            ("Video Killed the Radio Star", "Video Killed the Radio Star"),
            ("Song (Official", "Song (Official"),
            ("夜に駆ける【Official Video】", "夜に駆ける"),
        ] {
            assert_eq!(without_noise(title), clean, "{title}");
            assert_eq!(without_noise(clean), clean, "again");
        }
    }
}
