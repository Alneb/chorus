//! Who made the song an upload is called after. A video or a SoundCloud upload has one text and a
//! channel, and people write "Artist - Title" and "Title - Artist" alike. What was looked for tells
//! which; without it, the channel's own name, else the commoner "Artist - Title". (Always read that
//! way round until 2026-12-16: "Touch Off - UVERworld" was a song "UVERworld" by "Touch Off".)

use crate::matching::fold;
use crate::title::{Decoration, classify, mentions_live, names_a_part};
use crate::words::{Says, Text};

/// An upload's text as a song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub artist: String,
    pub title: String,
}

/// The text cut at its dashes, never inside brackets: "Push (2019 - Remaster)" is one part.
pub fn parts(text: &str) -> Vec<&str> {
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

/// `text` in letters and digits alone: "Night Time" and "Nighttime" are one name.
fn squeezed(text: &str) -> String {
    fold(text).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether `part` is called `title`, whatever its brackets add ("Paper Moon (8D Mix)") and however its words are
/// spaced.
pub fn is_titled(part: &str, title: &str) -> bool {
    let name = squeezed(title);
    let before = part.find(['(', '[', '【']).map_or(part, |at| &part[..at]);
    !name.is_empty() && (squeezed(part) == name || squeezed(before) == name)
}

/// "Artist - Topic" is the channel YouTube itself makes for an artist's records: the artist's name in it.
pub fn of_topic(channel: &str) -> Option<&str> {
    channel.trim().strip_suffix(" - Topic").map(str::trim).filter(|a| !a.is_empty())
}

/// `title` without the "Topic - " some players put before what such a channel plays, and without what only
/// tells of the upload.
pub fn unposted(title: &str) -> String {
    without_noise(title.strip_prefix("Topic - ").filter(|t| !t.trim().is_empty()).unwrap_or(title))
}

/// `title` as a song is called: without the number of the track before it where a zero shows that it is one
/// ("02 Paper Moon", "04. Wake Up"; "4. Sinfonie" and "99 Balloons" stay), and with one space where several stood.
pub fn tidied(title: &str) -> String {
    let title = one_spaced(title);
    let song = if title.starts_with('0') { unnumbered(&title) } else { &title };
    if song.starts_with(char::is_alphabetic) { song.to_owned() } else { title }
}

/// `text` with the first of the spaces that follow each other.
pub fn one_spaced(text: &str) -> String {
    let mut before = false;
    let mut again = |c: char| std::mem::replace(&mut before, c.is_whitespace()) && c.is_whitespace();
    text.trim().chars().filter(|c| !again(*c)).collect()
}

/// "04", "128": digits and nothing else.
pub fn is_number(part: &str) -> bool {
    (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
}

/// `part` without the track number written before it: "02. Nujabes", "08 Darude".
fn unnumbered(part: &str) -> &str {
    let digits = part.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &part[digits..];
    let name = match rest.strip_prefix(['.', ')']) {
        Some(name) if (1..=3).contains(&digits) => name,
        None if digits == 2 && part.starts_with('0') => rest,
        _ => return part,
    };
    // "1.5x" and "05th" are words of their own.
    let clean = name.trim_start_matches([' ', '-', '–']).trim_end();
    if name.starts_with(' ') && !clean.is_empty() { clean } else { part }
}

/// The text's parts without the number of the track before them: "04 - Fairy Flying", "1 - 02 Awakening" (disc
/// and track), "08 Darude - Sandstorm". A number may be somebody's name ("311 - Amber"): one that a person or
/// the channel is called stays, and so does one no zero, no second number and no third part shows to be a
/// track's. Whether a part of its own went, too.
fn without_number<'a>(mut parts: Vec<&'a str>, names: &[&str]) -> (Vec<&'a str>, bool) {
    if parts.len() < 2 {
        return (parts, false);
    }
    let first = parts[0];
    if names.iter().any(|n| fold(n) == fold(first) && !(is_number(n) && n.starts_with('0'))) {
        return (parts, false);
    }
    if !is_number(first) {
        parts[0] = unnumbered(first);
        return (parts, false);
    }
    let digits = parts[1].bytes().take_while(u8::is_ascii_digit).count();
    let second = (1..=2).contains(&digits) && parts[1][digits..].starts_with(' ');
    if !(first.starts_with('0') || second || parts.len() > 2) {
        return (parts, false);
    }
    parts.remove(0);
    if second && !first.starts_with('0') {
        parts[0] = parts[0][digits..].trim();
    }
    (parts, true)
}

/// The whole of it stands in one pair of brackets: it is about the song, and nobody's name.
fn in_brackets(part: &str) -> bool {
    let mut inside = part.chars();
    let (first, last) = (inside.next(), inside.next_back());
    first.and_then(shut).is_some_and(|c| last == Some(c)) && !inside.as_str().contains(['(', ')', '[', ']', '【', '】'])
}

/// A text without a dash that puts the song in quotes, "YOASOBI「アイドル」Official Music Video" or the artist behind
/// them, where one of `known` is exactly who stands beside them. What else is said stays with the song: it may be
/// a cover or a concert.
pub(crate) fn quoted(text: &str, known: &[&str]) -> Option<Named> {
    const QUOTES: [(char, char); 4] = [('「', '」'), ('『', '』'), ('“', '”'), ('"', '"')];
    let from = text.find(QUOTES.map(|(open, _)| open))?;
    let open = text[from..].chars().next()?;
    let (_, shut) = QUOTES.into_iter().find(|(o, _)| *o == open)?;
    let (song, behind) = text[from + open.len_utf8()..].split_once(shut)?;
    let (before, song, behind) = (text[..from].trim(), song.trim(), behind.trim());
    let (artist, said) = if before.is_empty() {
        known.iter().find_map(|k| Some((*k, after(behind, k)?)))?
    } else {
        (known.iter().find(|k| is_called(k, before)).copied()?, behind)
    };
    if song.is_empty() {
        return None;
    }
    let said = said.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | '|' | '/'));
    let title = if said.is_empty() || Text::of(said).is_about_upload() {
        song.to_owned()
    } else if said.starts_with(['(', '[', '【']) {
        format!("{song} {said}")
    } else {
        format!("{song} ({said})")
    };
    Some(Named { artist: artist.trim().to_owned(), title })
}

/// `text` as the song `title` by `artist` that was looked for; `None` when it doesn't name both.
pub fn as_wanted(text: &str, title: &str, artist: &str) -> Option<Named> {
    let (parts, _) = without_number(parts(text), &[artist]);
    if parts.len() < 2 {
        return quoted(text, &[artist]).filter(|n| is_titled(&n.title, title));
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

/// The last parts that tell of the upload or the version, and not who or what, taken off `parts`.
fn take_tail<'a>(parts: &mut Vec<&'a str>, numbered: bool) -> Vec<&'a str> {
    let mut tail = Vec::new();
    while parts.len() > 1 {
        let more = numbered || parts.len() > 2;
        let about = |p: &mut &str| Text::of(p).is_about_upload() || classify(p).is_some() || more && in_brackets(p);
        let Some(p) = parts.pop_if(about) else { break };
        tail.insert(0, p);
    }
    tail
}

/// A `title` whose text names nobody: by who was looked for, if it is that song, or by the channel.
fn of_nobody(title: String, channel: &[String], wanted: Option<(&str, &str)>) -> Option<Named> {
    let looked_for = wanted.filter(|(t, a)| same(&title, t) && !a.trim().is_empty() && !is_number(a));
    let artist = looked_for.map(|(_, a)| a).or_else(|| channel.iter().map(String::as_str).find(|c| !is_number(c)))?;
    Some(Named { artist: artist.trim().to_owned(), title })
}

/// Two texts name one, whatever their spelling.
fn is_called(a: &str, b: &str) -> bool {
    fold(a) == fold(b) && !fold(b).is_empty()
}

/// Whether the channel is that of the artist looked for.
fn of_the_artist(channel: &[String], wanted: Option<(&str, &str)>) -> bool {
    wanted.is_some_and(|(_, artist)| channel.iter().any(|c| is_called(c, artist)))
}

/// `text` as its uploader wrote it: the part the channel (or the artist looked for) is called is the
/// artist, else the one that isn't the title looked for, else the first. After a track's number the custom
/// is not to be trusted, and a text that names nobody is by who was looked for, if it is that song, or by
/// the channel. `wanted`: title and artist.
pub fn as_written(text: &str, channel: &[String], wanted: Option<(&str, &str)>) -> Option<Named> {
    // "Song - Live at Wembley" names no artist, "Song - Artist - Live at Wembley" does.
    let known: Vec<&str> = channel.iter().map(String::as_str).chain(wanted.map(|(_, artist)| artist)).collect();
    let (mut parts, numbered) = without_number(parts(text), &known);
    let tail = take_tail(&mut parts, numbered);
    let with = |song: &[&str]| song.iter().chain(&tail).copied().collect::<Vec<_>>().join(" - ");
    let [first, .., last] = parts[..] else {
        return if numbered { of_nobody(with(&parts), channel, wanted) } else { quoted(text, &known) };
    };
    let own =
        |p: &str| channel.iter().any(|c| is_called(c, p)) || wanted.is_some_and(|(_, artist)| is_called(artist, p));
    let song = |p: &str| wanted.is_some_and(|(title, _)| is_titled(p, title));
    if !own(first) && !own(last) {
        match (song(first), song(last)) {
            (false, false) if numbered => return of_nobody(with(&parts), channel, wanted),
            // "Night Time - A Game" on the artist's own channel: the song and where it is from, and nobody's name.
            (at_first, at_last) if at_first != at_last && of_the_artist(channel, wanted) => return None,
            // "Dark Land - A Game - Its Sequel": all that follows the song says whose it is.
            (true, false) => {
                return Some(Named { artist: parts[1..].join(" - "), title: with(&parts[..1]) });
            }
            _ => {}
        }
    }
    Some(if own(last) && !own(first) {
        Named { artist: last.to_owned(), title: with(&parts[..parts.len() - 1]) }
    } else {
        Named { artist: first.to_owned(), title: with(&parts[1..]) }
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

/// A bracket's closing half.
const fn shut(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '【' => Some('】'),
        _ => None,
    }
}

/// `title` without what only tells of the upload, in any language: "(Official Video)", "[Letra]",
/// "| Video Oficial", " - 4K". Outside brackets and bars it must say "official" or the picture's
/// quality, at the end; a title that is nothing else stays.
pub fn without_noise(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut rest = title;
    while let Some(from) = rest.find(['(', '[', '【']) {
        let Some((open, shut)) = rest[from..].chars().next().and_then(|c| Some((c, shut(c)?))) else { break };
        let Some(to) = rest[from..].find(shut).map(|i| from + i) else { break };
        let next = to + shut.len_utf8();
        if Text::of(&rest[from + open.len_utf8()..to]).is_about_upload() {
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
    while let Some(end) = noise_at_end(&out) {
        out.truncate(end);
    }
    let clean = out.trim().trim_end_matches(['|', '-', '–', '—', '/']).trim();
    if clean.is_empty() || clean.len() == title.trim().len() { title.trim().to_owned() } else { clean.to_owned() }
}

/// Where the text ends without the last words about the upload.
fn noise_at_end(text: &str) -> Option<usize> {
    let text = text.trim_end();
    if let Some(at) = text.rfind(['|', '│', '｜'])
        && at > 0
        && Text::of(&text[at..]).is_about_upload()
    {
        return Some(at);
    }
    let starts = |s: &str| s.char_indices().rev().find(|(_, c)| c.is_whitespace()).map(|(i, c)| i + c.len_utf8());
    // The picture's quality goes by itself where it stands apart ("Amor en 4K" is a title).
    let last = starts(text)?;
    let before = text[..last].trim_end();
    if before.ends_with([')', ']', '】', '|', '-', '–', '—']) && Text::of(&text[last..]).is_quality() {
        return Some(before.trim_end_matches(['-', '–', '—', '|']).len()).filter(|n| *n > 0);
    }
    // Else the words about it, two at least, when one says "official": a song may be called "Video".
    let (mut from, mut words, mut at) = (None, 0, text.len());
    while let Some(start) = starts(text[..at].trim_end()) {
        if text[start..].contains([')', ']', '】']) || !Text::of(&text[start..]).is_about_upload() {
            break;
        }
        words += 1;
        if Text::of(&text[start..at]).is_about_upload() {
            from = Some(start);
        }
        at = start;
    }
    from.filter(|f| words > 1 && Text::of(&text[*f..]).says_official())
}

/// An upload's text read as a song its artist is known to have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// The known title, and in one bracket what the text says of this recording:
    /// "Danza dell'autunno rosa (Directo Revenidas 2024, Vilaxoán)".
    pub title: String,
    /// Which of the known titles it is.
    pub song: usize,
}

/// Words that follow a known title without anything between: "Song en directo Madrid".
const LEADS_ON: [&str; 14] = ["at", "in", "from", "on", "en", "em", "a", "al", "au", "im", "desde", "dal", "no", "na"];

/// `text` as one of the songs its artist is known to have (their titles without decorations): a known
/// title at its start is the title, and the rest is about this recording. `None` when no known title is
/// there, the rest says nothing chorus understands, or it makes another song of it ("Part Two").
/// Longer titles go first, so "Red Rain" isn't "Red".
pub fn read(text: &str, known: &[&str]) -> Option<Read> {
    let text = without_noise(text);
    let (song, name, rest) = known
        .iter()
        .enumerate()
        .filter_map(|(i, name)| after(&text, name).filter(|r| !r.is_empty()).map(|rest| (i, name.trim(), rest)))
        .max_by_key(|(i, name, _)| (name.len(), std::cmp::Reverse(*i)))?;
    let apart = rest.starts_with(['(', '[', '【', '-', '–', '—', '|', '/', '·', '•', ':', '~', ',', '@']);
    let said: Vec<String> = segments(rest).into_iter().filter(|s| !Text::of(s).is_about_upload()).collect();
    if said.is_empty() {
        return Some(Read { title: name.to_owned(), song });
    }
    if said.iter().any(|s| names_a_part(s)) {
        return None;
    }
    let is_version = |s: &String| matches!(classify(s), Some(Decoration::Version(_)));
    let evening = said.iter().any(|s| names_a_day(s) || names_a_place(s));
    let fits = if apart { said.iter().any(is_version) || evening } else { leads_on(&said[0]) };
    if !fits {
        return None;
    }
    let live = if evening && !said.iter().any(is_version) && !mentions_live(&text) { "Live, " } else { "" };
    Some(Read { title: format!("{name} ({live}{})", said.join(", ")), song })
}

/// The first words of `rest` name a version by themselves, or with a place or year behind them: "Song
/// Cover Me" stays a title, "Song live at Wembley" is a concert.
fn leads_on(rest: &str) -> bool {
    let words: Vec<&str> = rest.split_whitespace().collect();
    let says = |n: &usize| matches!(Text::of(&words[..*n].join(" ")).says(), Some(Says::Version(_)));
    (1..=words.len().min(3)).find(says).is_some_and(|n| {
        let next = words.get(n).map(|w| fold(w));
        next.is_none_or(|w| LEADS_ON.contains(&w.as_str()) || w.starts_with(|c: char| c.is_ascii_digit()))
    })
}

/// The parts of what stands behind a title, without their marks and the picture's quality.
fn segments(rest: &str) -> Vec<String> {
    let marks = |c: char| matches!(c, '(' | ')' | '[' | ']' | '【' | '】' | '|' | '·' | '•' | '~' | '"' | '“' | '”');
    let rest = [" - ", " – ", " — ", " / "].iter().fold(rest.to_owned(), |text, dash| text.replace(dash, "|"));
    rest.split(marks)
        .map(|s| {
            let ends = |c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | '/' | ':' | ',' | '.' | '@');
            let words: Vec<&str> =
                s.trim_matches(ends).split_whitespace().filter(|w| !Text::of(w).is_quality()).collect();
            words.join(" ").trim_matches(ends).to_owned()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// A whole date ("12.07.2019", "2019-07-12"): an evening, not the year a record came out.
fn names_a_day(text: &str) -> bool {
    text.split_whitespace().any(|w| {
        let parts: Vec<&str> = w.split(['.', '-', '/', '‐']).collect();
        let number = |p: &&str| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
        parts.len() == 3 && parts.iter().all(number) && parts.iter().any(|p| p.len() == 4)
    })
}

/// A festival, a tour or a hall with a year or a name to it.
fn names_a_place(text: &str) -> bool {
    const PLACES: [&str; 26] = [
        "festival",
        "fest",
        "festa",
        "tour",
        "gira",
        "tournee",
        "arena",
        "stadium",
        "estadio",
        "stadion",
        "stade",
        "sala",
        "teatro",
        "teatre",
        "theatre",
        "theater",
        "auditorio",
        "plaza",
        "club",
        "sessions",
        "session",
        "sesion",
        "sesiones",
        "tiny",
        "фестиваль",
        "konserthus",
    ];
    let words: Vec<String> = fold(text).split(|c: char| !c.is_alphanumeric()).map(str::to_owned).collect();
    words.len() > 1 && words.iter().any(|w| PLACES.contains(&w.as_str()))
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
    fn a_song_in_quotes_is_told_from_its_artist() {
        for (text, want) in [
            ("Moth Choir「目覚め」Official Music Video", Some("目覚め")),
            ("「目覚め」 Moth Choir", Some("目覚め")),
            ("Moth Choir \"目覚め\" (Live)", Some("目覚め (Live)")),
            // Another's take of it says so still.
            ("Moth Choir「目覚め」covered by Paper Lung", Some("目覚め (covered by Paper Lung)")),
            ("Moth Choir「夜明け」", None),
            ("A Show「目覚め」", None),
            ("Moth Choir「目覚め", None),
        ] {
            let want = want.map(|t| ("Moth Choir".to_owned(), t.to_owned()));
            assert_eq!(wanted(text, "目覚め", "Moth Choir"), want, "{text}");
        }
        let of = |text: &str, channel: &str| as_written(text, &[channel.to_owned()], None).map(|n| (n.artist, n.title));
        let pair = |a: &str, t: &str| Some((a.to_owned(), t.to_owned()));
        assert_eq!(of("Moth Choir「目覚め」 - Live", "Moth Choir"), pair("Moth Choir", "目覚め (Live)"));
        assert_eq!(of("A Show「目覚め」", "Moth Choir"), None, "the show made no song");
    }

    #[test]
    fn a_song_and_where_it_is_from_name_no_artist() {
        let of = |text: &str, channel: &str, title: &str, artist: &str| {
            as_written(text, &[channel.to_owned()], Some((title, artist))).map(|n| (n.artist, n.title))
        };
        let pair = |a: &str, t: &str| Some((a.to_owned(), t.to_owned()));
        assert_eq!(of("Nighttime - A Game 4", "Moth Choir", "Night Time", "Moth Choir"), None);
        assert_eq!(of("A Game 4 - Nighttime", "Moth Choir", "Night Time", "Moth Choir"), None);
        assert_eq!(
            of("Slow Tide (Immersive | 8D Mix) - A Show OST", "Uploader", "Slow Tide", "Moth Choir"),
            pair("A Show OST", "Slow Tide (Immersive | 8D Mix)")
        );
        assert_eq!(
            of("Paper Lung - Slow Tide", "Uploader", "Slow Tide", "Moth Choir"),
            pair("Paper Lung", "Slow Tide")
        );
        assert_eq!(of("Paper Lung - Amber", "Moth Choir", "Slow Tide", "Moth Choir"), pair("Paper Lung", "Amber"));
        assert!(!is_titled("Slow Tide Two", "Slow Tide") && !is_titled("(Live)", "...") && is_titled("Tide.", "tide"));
    }

    #[test]
    fn a_tracks_number_is_nobodys_name() {
        let of = |text: &str, channel: &str, wanted: Option<(&str, &str)>| {
            let channel: Vec<String> = Some(channel.to_owned()).filter(|c| !c.is_empty()).into_iter().collect();
            as_written(text, &channel, wanted).map(|n| (n.artist, n.title))
        };
        let pair = |a: &str, t: &str| Some((a.to_owned(), t.to_owned()));
        for (text, channel, wish, want) in [
            ("04 - Fairy Flying", "Paper Moth", None, pair("Paper Moth", "Fairy Flying")),
            ("04 - Fairy Flying", "", None, None),
            ("04 - Fairy Flying", "", Some(("Fairy Flying", "Moth Choir")), pair("Moth Choir", "Fairy Flying")),
            ("1 - 02 目覚め", "Uploader", Some(("目覚め", "Moth Choir")), pair("Moth Choir", "目覚め")),
            (
                "01 - Moth Choir - Too Late",
                "Uploader",
                Some(("Too Late", "Moth Choir")),
                pair("Moth Choir", "Too Late"),
            ),
            ("08 Darude - Sandstorm", "Uploader", None, pair("Darude", "Sandstorm")),
            ("02. Nujabes - Ordinary Joe", "Uploader", None, pair("Nujabes", "Ordinary Joe")),
            (
                "068 - The Last Gate - (A Game - Its Sequel)",
                "",
                Some(("The Last Gate", "Moth Choir")),
                pair("Moth Choir", "The Last Gate - (A Game - Its Sequel)"),
            ),
            // Which of two is the artist can't be told, so it is the channel's.
            (
                "05 - Song For a Son - Somebody Else",
                "Paper Moth",
                None,
                pair("Paper Moth", "Song For a Son - Somebody Else"),
            ),
            // These numbers are names.
            ("311 - Amber", "Uploader", None, pair("311", "Amber")),
            ("311 - Amber - Something", "311", None, pair("311", "Amber - Something")),
            ("2 Mello - Getaway", "Uploader", None, pair("2 Mello", "Getaway")),
            ("100 gecs - Hollywood Baby", "Uploader", None, pair("100 gecs", "Hollywood Baby")),
        ] {
            assert_eq!(of(text, channel, wish), want, "{text}");
        }
        assert_eq!(
            wanted("01 - Moth Choir - Too Late", "Too Late", "Moth Choir"),
            Some(("Moth Choir".to_owned(), "Too Late".to_owned()))
        );
        assert_eq!(wanted("04 - Too Late", "Too Late", "04"), None);
    }

    #[test]
    fn a_track_number_with_a_zero_and_spare_spaces_go() {
        for (text, want) in [
            ("02 Paper Moon", "Paper Moon"),
            ("04. Wake  Up, Get Up", "Wake Up, Get Up"),
            ("02 目覚め", "目覚め"),
            ("  Paper   Moon  -  1969 ", "Paper Moon - 1969"),
            ("4. Sinfonie", "4. Sinfonie"),
            ("99 Balloons", "99 Balloons"),
            ("007 Theme", "007 Theme"),
            ("02 09", "02 09"),
            ("05th Avenue", "05th Avenue"),
            ("02", "02"),
            ("", ""),
        ] {
            assert_eq!(tidied(text), want, "{text}");
        }
        assert_eq!(one_spaced("風\u{3000}の歌"), "風\u{3000}の歌", "one space stays the one it is");
    }

    #[test]
    fn youtubes_own_channels_name_the_artist() {
        assert_eq!(
            (of_topic("Moth Choir - Topic"), of_topic("Hot Topic"), of_topic(" - Topic")),
            (Some("Moth Choir"), None, None)
        );
        assert_eq!(unposted("Topic - Paper Moon (Official Audio)"), "Paper Moon");
        assert_eq!(unposted("Topic - "), "Topic");
        assert_eq!(unposted("Off Topic - Song"), "Off Topic - Song");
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
        assert_eq!(
            of("Dark Land - The Moth Game - A Sequel (SNES)", "Dark Land", "Moth Choir"),
            pair("The Moth Game - A Sequel (SNES)", "Dark Land")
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
            ("Volvió la luz (Video Oficial)", "Volvió la luz"),
            ("Canción (Vídeo oficial)", "Canción"),
            ("Canción [Audio Oficial]", "Canción"),
            ("Canción (Videoclip oficial)", "Canción"),
            ("Canzone (Video Ufficiale)", "Canzone"),
            ("Canción Video Oficial", "Canción"),
            ("Chanson | Clip officiel", "Chanson"),
            ("Песня (Официальный клип)", "Песня"),
            ("Song (Live) 4K", "Song (Live)"),
            ("Song - 4K", "Song"),
            ("Amor en 4K", "Amor en 4K"),
            ("Soy Oficial", "Soy Oficial"),
            ("You and Official Video", "You and"),
            ("India - Video", "India - Video"),
        ] {
            assert_eq!(without_noise(title), clean, "{title}");
            assert_eq!(without_noise(clean), clean, "again");
        }
    }

    #[test]
    fn a_known_song_is_the_title_and_the_rest_is_about_the_recording() {
        let known = ["Danza dell'autunno rosa", "Red", "Red Rain", "Tubular Bells", "Love"];
        for (text, title) in [
            (
                "Danza dell'autunno rosa - Directo Revenidas 2024 - Vilaxoán - 4K",
                Some("Danza dell'autunno rosa (Directo Revenidas 2024, Vilaxoán)"),
            ),
            ("DANZA DELL’AUTUNNO ROSA (Dal vivo) [4K]", Some("Danza dell'autunno rosa (Dal vivo)")),
            ("Red Rain | Live @ Wembley 1986 [HD]", Some("Red Rain (Live @ Wembley 1986)")),
            ("Red en directo Madrid", None),
            ("Red en directo", Some("Red (en directo)")),
            ("Red live at Wembley", Some("Red (live at Wembley)")),
            ("Red - 12.07.2019 Lyon", Some("Red (Live, 12.07.2019 Lyon)")),
            ("Red - Rock Festival 2019", Some("Red (Live, Rock Festival 2019)")),
            ("Red (Akustische Version)", Some("Red (Akustische Version)")),
            // Another song, or nothing that says it isn't.
            ("Tubular Bells - Part Two", None),
            ("Tubular Bells II", None),
            ("Love Me Do", None),
            ("Love Live Forever", None),
            ("Red (1974)", None),
            ("Red", None),
            ("Red (Official Video)", None),
            ("Something else (Live)", None),
        ] {
            assert_eq!(read(text, &known).map(|r| r.title).as_deref(), title, "{text}");
        }
    }

    #[test]
    fn what_was_read_reads_the_same_again() {
        let known = ["Danza dell'autunno rosa"];
        let first = read("Danza dell'autunno rosa - Directo Revenidas 2024 - Vilaxoán - 4K", &known).unwrap();
        assert_eq!(read(&first.title, &known).unwrap().title, first.title);
        let title = crate::title::Title::parse(&first.title);
        assert_eq!(title.core(), "Danza dell'autunno rosa");
        assert_eq!(title.version(), crate::title::RecordingVersion::Live);
    }
}
