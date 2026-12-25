//! Discogs' public file of all releases (<https://data.discogs.com>, CC0): one `<release …>` after another in one stream of
//! some 60 GB. What is read is who did what on which songs; the rest of a release goes by.
//!
//! Unlike the API's answers these may be kept (docs/design/METADATA.md §9.4).

use chorus_domain::catalog::CreditRole;
use chorus_domain::lyrics_file::unescaped;

/// The end of a release in the file.
const END: &[u8] = b"</release>";

/// A release, as far as it says who took part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRelease {
    pub id: u64,
    /// Its artists, without the number Discogs adds to a name others have too.
    pub artists: Vec<String>,
    pub title: String,
    pub barcodes: Vec<String>,
    pub songs: Vec<FileSong>,
    /// Said of the whole release.
    pub people: Vec<Person>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSong {
    pub title: String,
    /// Said of this song.
    pub people: Vec<Person>,
}

/// What one person or group did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Discogs' number of the artist; 0 where it has none.
    pub id: u64,
    pub name: String,
    /// As the cover prints the name, where that is another.
    pub credited_as: Option<String>,
    pub role: CreditRole,
    /// What the role leaves out, in Discogs' words: "electric guitar".
    pub what: Option<String>,
}

/// Cuts the stream into releases.
#[derive(Debug, Default)]
pub struct Cutter {
    rest: Vec<u8>,
    /// Where in `rest` no end can begin before.
    seen: usize,
}

impl Cutter {
    /// The next piece of the stream; each release it completes goes to `each`, as the file has it.
    pub fn read(&mut self, piece: &[u8], mut each: impl FnMut(&str)) {
        self.rest.extend_from_slice(piece);
        let mut from = 0;
        while let Some(at) = found(&self.rest[self.seen.max(from)..], END) {
            let end = self.seen.max(from) + at;
            // A damaged release is none; the others are.
            if let Ok(text) = std::str::from_utf8(&self.rest[from..end]) {
                each(text);
            }
            from = end + END.len();
        }
        self.rest.drain(..from);
        self.seen = self.rest.len().saturating_sub(END.len());
    }
}

fn found(within: &[u8], what: &[u8]) -> Option<usize> {
    let first = what.first()?;
    let mut from = 0;
    loop {
        let at = from + within.get(from..)?.iter().position(|b| b == first)?;
        if within[at..].starts_with(what) {
            return Some(at);
        }
        from = at + 1;
    }
}

/// The artist and the title of a release, without reading the rest: nearly all of them are nobody's here.
pub fn name_of(release: &str) -> Option<(String, String)> {
    let artists = inner(release, "artists")?;
    let after = &release[release.find("</artists>")?..];
    Some((plain_name(inner(artists, "name")?), text(inner(after, "title")?)))
}

/// Everything of a release that says who took part.
pub fn read(release: &str) -> Option<FileRelease> {
    let id = release.split_once("<release id=\"")?.1.split('"').next()?.parse().ok()?;
    let (head, songs) = release.split_once("<tracklist>").unwrap_or((release, ""));
    let songs = songs.split_once("</tracklist>").map_or(songs, |s| s.0);
    let artists = inner(head, "artists")?;
    let title = text(inner(&head[head.find("</artists>")?..], "title")?);
    // A medley's parts stand in the song they are of; they are songs of their own.
    let mut places = Vec::new();
    let mut read = Vec::new();
    for song in songs.split("<track>").skip(1) {
        // A heading has no place.
        let place = inner(song, "position").map(text).unwrap_or_default();
        let Some(title) = inner(song, "title").map(text) else { continue };
        if place.is_empty() {
            continue;
        }
        let people = inner(song, "extraartists").map(|p| people(p).map(|(p, _)| p).collect()).unwrap_or_default();
        places.push(place);
        read.push(FileSong { title, people });
    }
    let mut of_all = Vec::new();
    for (person, on) in inner(head, "extraartists").into_iter().flat_map(people) {
        match on {
            None => of_all.push(person),
            Some(on) => {
                for i in songs_named(&on, &places) {
                    read[i].people.push(person.clone());
                }
            }
        }
    }
    Some(FileRelease {
        id,
        artists: elements(artists, "artist").filter_map(|a| inner(a, "name")).map(plain_name).collect(),
        title,
        barcodes: barcodes(release),
        songs: read,
        people: of_all,
    })
}

/// Each person with each thing they did, and the songs they did it on, when it wasn't on all.
fn people(list: &str) -> impl Iterator<Item = (Person, Option<String>)> + '_ {
    elements(list, "artist").flat_map(|a| {
        let name = inner(a, "name").map(plain_name).unwrap_or_default();
        let as_printed = inner(a, "anv").map(text).filter(|n| !n.is_empty() && *n != name);
        let id = inner(a, "id").and_then(|i| i.parse().ok()).unwrap_or(0);
        let on = inner(a, "tracks").map(text).filter(|t| !t.is_empty());
        let roles = if name.is_empty() { Vec::new() } else { roles(&inner(a, "role").map(text).unwrap_or_default()) };
        roles.into_iter().map(move |(role, what)| {
            (Person { id, name: name.clone(), credited_as: as_printed.clone(), role, what }, on.clone())
        })
    })
}

/// The numbers under the bars, as digits alone.
pub(super) fn barcodes(release: &str) -> Vec<String> {
    let of = |tag: &str| {
        let value = tag.split_once(" value=\"")?.1.split('"').next()?;
        let digits: String = value.chars().filter(char::is_ascii_digit).collect();
        (digits.len() >= 8).then_some(digits)
    };
    release.split("<identifier type=\"Barcode\"").skip(1).filter_map(|t| of(t.split_once("/>")?.0)).collect()
}

/// "1 to 3, 7", "A1, B2 to B4", "1-2 to 1-5": the songs by where they stand. A place the release doesn't have says
/// nothing, and neither does a list that isn't one.
fn songs_named(on: &str, places: &[String]) -> Vec<usize> {
    let at = |p: &str| places.iter().position(|q| q.eq_ignore_ascii_case(p.trim()));
    let mut out = Vec::new();
    for part in on.split(',') {
        let ends = part.split_once(" to ").map_or((part, part), |(a, b)| (a, b));
        if let (Some(from), Some(to)) = (at(ends.0), at(ends.1)) {
            out.extend(from..=to);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Discogs' words for what somebody did, ours, and what ours leaves out.
const ROLES: [(&str, CreditRole, &str); 42] = [
    ("written-by", CreditRole::Writer, ""),
    ("written by", CreditRole::Writer, ""),
    ("songwriter", CreditRole::Writer, ""),
    ("music by", CreditRole::Composer, ""),
    ("composed by", CreditRole::Composer, ""),
    ("score", CreditRole::Composer, ""),
    ("lyrics by", CreditRole::Lyricist, ""),
    ("words by", CreditRole::Lyricist, ""),
    ("libretto by", CreditRole::Librettist, ""),
    ("arranged by", CreditRole::Arranger, ""),
    ("orchestrated by", CreditRole::Orchestrator, ""),
    ("producer", CreditRole::Producer, ""),
    ("co-producer", CreditRole::Producer, "co-producer"),
    ("executive-producer", CreditRole::Producer, "executive"),
    ("executive producer", CreditRole::Producer, "executive"),
    ("engineer", CreditRole::Engineer, ""),
    ("recorded by", CreditRole::Engineer, "recording"),
    ("tracking by", CreditRole::Engineer, "recording"),
    ("edited by", CreditRole::Engineer, "editing"),
    ("mixed by", CreditRole::Mixer, ""),
    ("mastered by", CreditRole::Mastering, ""),
    ("remastered by", CreditRole::Mastering, "remastering"),
    ("lacquer cut by", CreditRole::Mastering, "lacquer cut"),
    ("remix", CreditRole::Remixer, ""),
    ("dj mix", CreditRole::DjMixer, ""),
    ("compiled by", CreditRole::Compiler, ""),
    ("conductor", CreditRole::Conductor, ""),
    ("orchestra", CreditRole::Orchestra, ""),
    ("choir", CreditRole::Choir, ""),
    ("chorus", CreditRole::Choir, ""),
    ("featuring", CreditRole::Featured, ""),
    ("performer", CreditRole::Performer, ""),
    ("musician", CreditRole::Performer, ""),
    ("band", CreditRole::Performer, ""),
    ("soloist", CreditRole::Performer, "soloist"),
    ("concertmaster", CreditRole::Performer, "concertmaster"),
    ("strings", CreditRole::Performer, "strings"),
    ("horns", CreditRole::Performer, "horns"),
    ("brass", CreditRole::Performer, "brass"),
    ("woodwind", CreditRole::Performer, "woodwind"),
    ("programmed by", CreditRole::Performer, "programming"),
    ("voice", CreditRole::Performer, "voice"),
];

/// What an instrument's name has in it.
const PLAYED: [&str; 62] = [
    "guitar",
    "bass",
    "drum",
    "vocal",
    "piano",
    "keyboard",
    "organ",
    "synth",
    "saxophone",
    "trumpet",
    "violin",
    "cello",
    "viola",
    "flute",
    "percussion",
    "banjo",
    "trombone",
    "clarinet",
    "harmonica",
    "mandolin",
    "fiddle",
    "accordion",
    "bagpipe",
    "tabla",
    "harp",
    "sitar",
    "lute",
    "horn",
    "rhodes",
    "bouzouki",
    "whistle",
    "mellotron",
    "conga",
    "bongo",
    "tambourine",
    "marimba",
    "vibraphone",
    "xylophone",
    "glockenspiel",
    "timpani",
    "timbales",
    "cymbal",
    "bell",
    "oboe",
    "bassoon",
    "cornet",
    "tuba",
    "recorder",
    "clavinet",
    "theremin",
    "vocoder",
    "ukulele",
    "balalaika",
    "sampler",
    "turntables",
    "scratches",
    "handclaps",
    "melodica",
    "harmonium",
    "electronics",
    "cajón",
    "zither",
];

/// "Guitar [Lead], Producer": one of ours for each, with its words. Who made the sleeve or the coffee is left out.
fn roles(said: &str) -> Vec<(CreditRole, Option<String>)> {
    let mut out = Vec::new();
    for one in outside_brackets(said) {
        let (name, detail) =
            one.split_once('[').map_or((one, None), |(n, d)| (n, Some(d.trim_end_matches([']', ' ']))));
        let name = name.trim().to_lowercase();
        let known = ROLES.iter().find(|(theirs, ..)| *theirs == name).map(|(_, role, word)| (*role, *word));
        let played = || PLAYED.iter().any(|p| name.contains(p)).then_some((CreditRole::Performer, name.as_str()));
        let Some((role, word)) = known.or_else(played) else { continue };
        let words: Vec<&str> = [Some(word), detail].into_iter().flatten().filter(|w| !w.is_empty()).collect();
        let what = (!words.is_empty()).then(|| words.join(", "));
        if !out.contains(&(role, what.clone())) {
            out.push((role, what));
        }
    }
    out
}

/// The parts between commas, but not those within brackets: "Guitar [Lead, Rhythm], Bass".
fn outside_brackets(said: &str) -> Vec<&str> {
    let (mut out, mut deep, mut from) = (Vec::new(), 0_u32, 0);
    for (i, c) in said.char_indices() {
        match c {
            '[' => deep += 1,
            ']' => deep = deep.saturating_sub(1),
            ',' if deep == 0 => {
                out.push(&said[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&said[from..]);
    out
}

/// What stands in the first `<tag>` without attributes.
fn inner<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let from = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let len = xml[from..].find(&format!("</{tag}>"))?;
    Some(&xml[from..from + len])
}

/// Each `<tag>` after the other; none holds another of its name.
fn elements<'a>(xml: &'a str, tag: &'static str) -> impl Iterator<Item = &'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut rest = xml;
    std::iter::from_fn(move || {
        let from = rest.find(&open)? + open.len();
        let len = rest[from..].find(&close)?;
        let one = &rest[from..from + len];
        rest = &rest[from + len + close.len()..];
        Some(one)
    })
}

fn text(xml: &str) -> String {
    unescaped(xml).trim().to_owned()
}

/// "Queen (12)" is the twelfth Queen there, called Queen. A star at the end is no part of a name either.
fn plain_name(xml: &str) -> String {
    let name = text(xml);
    let numbered = name.strip_suffix(')').and_then(|n| n.rsplit_once(" ("));
    match numbered {
        Some((name, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => name.to_owned(),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up, in the file's own shape.
    const PAGE: &str = r#"
<release id="77" status="Accepted"><images><image type="primary" uri=""/></images><artists><artist><id>5</id><name>Quay &amp; Sons (3)</name></artist></artists><title>Low Water</title><labels><label name="Pier" catno="P 1" id="9"/></labels><extraartists><artist><id>11</id><name>Ana Mora</name><role>Producer, Guitar [Lead, Slide]</role></artist><artist><id>12</id><name>Jo Reed</name><anv>J. Reed</anv><role>Drums</role><tracks>A1 to B1, Z9</tracks></artist><artist><id>13</id><name>Kim Fold</name><role>Photography By, Sleeve</role></artist></extraartists><tracklist><track><position/><title>Side one</title></track><track><position>A1</position><title>Ebb</title><duration>3:00</duration></track><track><position>A2</position><title>Slack</title><extraartists><artist><id>14</id><name>Lu</name><role>Vocals</role></artist></extraartists></track><track><position>B1</position><title>Flood</title></track><track><position>B2</position><title>Neap</title></track></tracklist><identifiers><identifier type="Barcode" description="Text" value="5 012345 678900"/><identifier type="Matrix / Runout" value="12345678901"/></identifiers>"#;

    #[test]
    fn a_release_says_who_did_what_on_which_songs() {
        assert_eq!(name_of(PAGE), Some(("Quay & Sons".into(), "Low Water".into())));
        let r = read(PAGE).unwrap();
        assert_eq!(
            (r.id, r.title.as_str(), r.barcodes.as_slice()),
            (77, "Low Water", &["5012345678900".to_owned()][..])
        );
        let all: Vec<_> = r.people.iter().map(|p| (p.name.as_str(), p.role, p.what.as_deref())).collect();
        assert_eq!(
            all,
            [
                ("Ana Mora", CreditRole::Producer, None),
                ("Ana Mora", CreditRole::Performer, Some("guitar, Lead, Slide"))
            ],
            "who took the photographs is no part of the music"
        );
        let songs: Vec<(&str, Vec<&str>)> =
            r.songs.iter().map(|s| (s.title.as_str(), s.people.iter().map(|p| p.name.as_str()).collect())).collect();
        assert_eq!(
            songs,
            [("Ebb", vec!["Jo Reed"]), ("Slack", vec!["Lu", "Jo Reed"]), ("Flood", vec!["Jo Reed"]), ("Neap", vec![])]
        );
        assert_eq!(r.songs[0].people[0].credited_as.as_deref(), Some("J. Reed"));
    }

    #[test]
    fn the_stream_is_cut_wherever_its_pieces_end() {
        let file = format!("<releases>{PAGE}</release>\n<release id=\"78\"></release></releases>");
        for size in [1, 7, 4096] {
            let (mut cutter, mut ids) = (Cutter::default(), Vec::new());
            for piece in file.as_bytes().chunks(size) {
                cutter.read(piece, |r| ids.push((read(r).map(|r| r.id), r.contains("id=\"78\""))));
            }
            assert_eq!(ids, [(Some(77), false), (None, true)], "pieces of {size}");
        }
    }

    #[test]
    fn songs_are_named_one_by_one_and_from_one_to_another() {
        let places: Vec<String> = ["1-1", "1-2", "1-3", "2-1"].map(String::from).to_vec();
        assert_eq!(songs_named("1-2 to 2-1", &places), [1, 2, 3]);
        assert_eq!(songs_named("1-1, 1-3,2-1", &places), [0, 2, 3]);
        assert!(songs_named("all but the last", &places).is_empty());
    }

    #[test]
    fn a_name_loses_its_number_and_no_more() {
        assert_eq!(
            ["Queen (12)", "Sunn O)))", "Heart (Live)", "Blink (182"].map(plain_name),
            ["Queen", "Sunn O)))", "Heart (Live)", "Blink (182"]
        );
    }
}
