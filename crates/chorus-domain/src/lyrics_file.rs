//! Lyrics files in other formats, turned into LRC: `SubRip` subtitles (`.srt`) and TTML (`.ttml`, what
//! Apple Music and lyric editors write). The store and every client then know one format
//! (docs/design/LYRICS.md §5).

use std::borrow::Cow;

use crate::library_file::Sidecar;
use crate::lyrics::{Line, Lyrics, Version};
use crate::time::{DurationMs, Position};

/// The text of a sidecar as LRC. LRC and plain text pass as they are; so does a file whose name
/// promises a format it doesn't hold.
pub fn as_lrc(sidecar: Sidecar, text: &str) -> Cow<'_, str> {
    let made = match sidecar {
        Sidecar::Lrc | Sidecar::PlainText => None,
        Sidecar::Srt => srt(text),
        Sidecar::Ttml => ttml(text),
    };
    made.map_or(Cow::Borrowed(text), Cow::Owned)
}

/// The words of the song between `from` and `until` in a longer file, out of `whole`, the lyrics of all of it: the lines
/// that begin there, timed from the song's beginning. `None`: it has none there, or they aren't timed, so nothing tells
/// which song they are of.
pub fn part_of(whole: &Version, from: DurationMs, until: Option<DurationMs>) -> Option<Version> {
    let Lyrics::Synced(all) = whole.lyrics() else { return None };
    let shifted = |at: Position| stamp(at.0.saturating_sub(from.0));
    let here = all.lines().iter().filter(|l| l.at().0 >= from.0 && until.is_none_or(|u| l.at().0 < u.0));
    let line = |l: &Line| {
        let mut out = format!("[{}]", shifted(l.at()));
        for w in l.words() {
            out.extend(["<", &shifted(w.at()), ">", w.text()]);
        }
        if l.words().is_empty() {
            out.push_str(l.text());
        }
        out
    };
    // Only pauses: nothing is sung.
    here.clone().find(|l| !l.text().is_empty())?;
    let body = here.map(line).collect::<Vec<_>>().join("\n");
    Version::from_text(&body, whole.kind(), whole.language().cloned())
}

fn stamp(ms: u64) -> String {
    format!("{:02}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// `text` on one line, its runs of white space one space each.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Each cue is a line at its start. `None`: no cue.
fn srt(text: &str) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cue: Option<(u64, String)> = None;
    let mut close = |cue: &mut Option<(u64, String)>| {
        if let Some((at, words)) = cue.take() {
            out.push(format!("[{}]{}", stamp(at), one_line(&without_marks(&words))));
        }
    };
    for line in text.lines() {
        if let Some((start, _)) = line.split_once("-->") {
            close(&mut cue);
            cue = clock(&start.trim().replace(',', ".")).map(|at| (at, String::new()));
        } else if line.trim().is_empty() {
            close(&mut cue);
        } else if let Some((_, words)) = &mut cue {
            words.push(' ');
            words.push_str(line);
        }
    }
    close(&mut cue);
    (!out.is_empty()).then(|| out.join("\n"))
}

/// Without `<i>` and `{\an8}` marks. A `<` or `{` that opens none is text.
fn without_marks(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['<', '{']) {
        let (before, mark) = rest.split_at(at);
        out.push_str(before);
        let (opens, inner) = mark.split_at(1);
        let (is_mark, end) = if opens == "<" {
            (inner.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic()), '>')
        } else {
            (inner.starts_with('\\'), '}')
        };
        rest = match inner.find(end) {
            Some(close) if is_mark => &inner[close + 1..],
            _ => {
                out.push_str(opens);
                inner
            }
        };
    }
    out.push_str(rest);
    out
}

/// `hh:mm:ss.fff`, `mm:ss.fff` or `ss.fff` in milliseconds.
fn clock(s: &str) -> Option<u64> {
    let mut parts = s.rsplit(':');
    let seconds = decimal(parts.next()?)?;
    let mut whole = 0;
    for (unit, part) in [60_000u64, 3_600_000].into_iter().zip(parts.by_ref()) {
        whole += digits(part)?.checked_mul(unit)?;
    }
    if parts.next().is_some() { None } else { seconds.checked_add(whole) }
}

fn digits(s: &str) -> Option<u64> {
    (!s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

/// `12.5` in thousandths; what is finer is cut.
fn decimal(s: &str) -> Option<u64> {
    let (whole, part) = s.split_once('.').unwrap_or((s, "0"));
    digits(part)?;
    let thousandths = digits(&format!("{part:0<3}")[..3])?;
    Some(digits(whole)? * 1000 + thousandths)
}

/// A TTML time in milliseconds: a clock, or a count of `h`, `m`, `s` or `ms`. Frames and ticks (`12f`)
/// are no lyrics file's and give `None`.
fn ttml_time(s: &str) -> Option<u64> {
    let s = s.trim();
    let unit = s.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ':'));
    let count = &s[..s.len() - unit.len()];
    match unit {
        "" => clock(count),
        "s" => decimal(count),
        "ms" => decimal(count).map(|n| n / 1000),
        "m" => decimal(count)?.checked_mul(60),
        "h" => decimal(count)?.checked_mul(3600),
        _ => None,
    }
}

/// A line while its `<p>` is read.
#[derive(Default)]
struct Paragraph {
    at: Option<u64>,
    /// Text with the time it starts at, where one is given.
    words: Vec<(Option<u64>, String)>,
}

impl Paragraph {
    fn push(&mut self, text: &str) {
        if let Some((_, word)) = self.words.last_mut() {
            word.push_str(text);
        } else if !text.trim().is_empty() {
            self.words.push((None, text.to_owned()));
        }
    }

    /// The line in LRC; `None`: it says nothing.
    fn line(mut self) -> Option<String> {
        self.words.retain(|(_, t)| !t.trim().is_empty());
        let first = self.words.iter().find_map(|(at, _)| *at);
        // The standard counts a word from its line's start, what everybody writes is the song's time: a
        // word before its line can only be the former.
        let from = self.at.filter(|at| first.is_some_and(|w| w < *at)).unwrap_or(0);
        let mut out = String::new();
        for (at, text) in &self.words {
            let text = spaced(text, out.is_empty() || out.ends_with(' '));
            if let Some(at) = at {
                out.extend(["<", &stamp(at + from), ">"]);
            }
            out.push_str(&text);
        }
        if self.words.is_empty() {
            return None;
        }
        let at = self.at.or(first).map(|at| format!("[{}]", stamp(at))).unwrap_or_default();
        Some(format!("{at}{}", out.trim_end()))
    }
}

/// `text` with its white space as single spaces, none at the start when one is there already.
fn spaced(text: &str, after_space: bool) -> String {
    let edge = |c: Option<char>| if c.is_some_and(char::is_whitespace) { " " } else { "" };
    let before = if after_space { "" } else { edge(text.chars().next()) };
    format!("{before}{}{}", one_line(text), edge(text.chars().last()))
}

/// Each `<p>` is a line, its timed `<span>`s the words. Translations and romanisations an editor put
/// inside the line are left out. `None`: no line.
fn ttml(text: &str) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line: Option<Paragraph> = None;
    // For every open `<span>`: is it left out?
    let mut spans: Vec<bool> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let (before, tag) = rest.split_at(open);
        let left_out = spans.contains(&true);
        if let Some(p) = line.as_mut().filter(|_| !left_out) {
            p.push(&unescaped(before));
        }
        if let Some(skipped) = past_comment(tag) {
            rest = skipped;
            continue;
        }
        let Some(end) = tag.find('>') else { break };
        let inner = &tag[1..end];
        rest = &tag[end + 1..];
        let closed = inner.ends_with('/');
        match name_of(inner) {
            "tt" => out.extend(attribute(inner, "lang").map(|l| format!("[la:{l}]"))),
            "p" if !closed => line = Some(Paragraph { at: time_of(inner), ..Paragraph::default() }),
            "/p" => {
                out.extend(line.take().and_then(Paragraph::line));
                spans.clear();
            }
            "span" if !closed => {
                spans.push(matches!(attribute(inner, "role"), Some("x-translation" | "x-roman")));
                if let (Some(p), Some(at), false) = (&mut line, time_of(inner), spans.contains(&true)) {
                    p.words.push((Some(at), String::new()));
                }
            }
            "/span" => {
                spans.pop();
            }
            "br" => {
                if let Some(p) = &mut line {
                    p.push(" ");
                }
            }
            _ => {}
        }
    }
    out.iter().any(|l| !l.starts_with("[la:")).then(|| out.join("\n"))
}

/// What follows a comment, a `<?…?>` or a `<!…>` at the start of `tag`; `None`: it is none.
fn past_comment(tag: &str) -> Option<&str> {
    let end = if tag.starts_with("<!--") {
        "-->"
    } else if tag.starts_with("<?") {
        "?>"
    } else {
        return None;
    };
    Some(tag.split_once(end).map_or("", |(_, rest)| rest))
}

/// A tag's name without its namespace, `/p` for an end.
fn name_of(tag: &str) -> &str {
    let name = tag.split(|c: char| c.is_whitespace()).next().unwrap_or_default();
    let name = if name.len() > 1 { name.trim_end_matches('/') } else { name };
    match name.split_once(':') {
        Some((space, local)) if space.starts_with('/') => match local {
            "p" => "/p",
            "span" => "/span",
            _ => "",
        },
        Some((_, local)) => local,
        None => name,
    }
}

fn time_of(tag: &str) -> Option<u64> {
    ttml_time(attribute(tag, "begin")?)
}

/// The value of an attribute, whatever its namespace.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some((before, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, next) = after[1..].split_once(quote)?;
        let key = before.split_whitespace().next_back().unwrap_or_default();
        if key.rsplit(':').next() == Some(name) {
            return Some(value);
        }
        rest = next;
    }
    None
}

/// XML's own character references, and numeric ones; an unknown one stays as it is written.
pub fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let known = rest.find(';').and_then(|end| Some((character(&rest[1..end])?, end)));
        let next = if let Some((c, end)) = known {
            out.push(c);
            end + 1
        } else {
            out.push('&');
            1
        };
        rest = &rest[next..];
    }
    out.push_str(rest);
    out
}

fn character(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code =
                number.strip_prefix('x').map_or_else(|| number.parse().ok(), |h| u32::from_str_radix(h, 16).ok());
            char::from_u32(code?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::{LyricsKind, LyricsSync, Version};

    fn version(sidecar: Sidecar, text: &str) -> Version {
        Version::from_text(&as_lrc(sidecar, text), LyricsKind::Original, None).unwrap()
    }

    #[test]
    fn subtitles_become_timed_lines() {
        let text = "\u{feff}1\r\n00:00:12,340 --> 00:00:15,000\r\n<i>Tell me</i>\r\nI belong\r\n\r\n\
                    2\r\n01:02:03,4 --> 01:02:05,000\r\n{\\an8}2 < 3 {ok}\r\n";
        assert_eq!(as_lrc(Sidecar::Srt, text), "[00:12.340]Tell me I belong\n[62:03.400]2 < 3 {ok}");
        assert_eq!(version(Sidecar::Srt, text).sync(), LyricsSync::Line);
        let lrc = "[00:01.00] LRC named .srt";
        assert_eq!(as_lrc(Sidecar::Srt, lrc), lrc);
    }

    #[test]
    fn ttml_words_keep_their_times() {
        let text = r#"<?xml version="1.0"?><!-- <p>no</p> -->
<tt xmlns="http://www.w3.org/ns/ttml" itunes:timing="Word" xml:lang="es"><head><metadata>
<ttm:agent type="person" xml:id="v1"/></metadata></head><body dur="3:10.5"><div begin="9.5">
<p begin="9.5" end="12.0" ttm:agent="v1"><span begin="9.5" end="9.9">Buenos</span> <span begin="10.02" end="11">d&#237;</span><span begin="11">as &amp; m&aacute;s</span><span ttm:role="x-translation" xml:lang="en">Good day</span></p>
<p begin="00:01:02.5"><span begin="0s">rel</span> <span begin="500ms">ative</span></p>
<p begin="1:10"/><p begin="1:11">two<br/>rows</p></div></body></tt>"#;
        let lrc = as_lrc(Sidecar::Ttml, text);
        assert_eq!(
            lrc,
            "[la:es]\n[00:09.500]<00:09.500>Buenos <00:10.020>dí<00:11.000>as & m&aacute;s\n\
             [01:02.500]<01:02.500>rel <01:03.000>ative\n[01:11.000]two rows"
        );
        let v = version(Sidecar::Ttml, text);
        assert_eq!(v.sync(), LyricsSync::Word);
        assert_eq!(v.language().map(ToString::to_string).as_deref(), Some("es"));
    }

    #[test]
    fn a_song_in_a_longer_file_gets_its_lines_of_the_whole() {
        let of = |text: &str| Version::from_text(text, LyricsKind::Original, None).unwrap();
        let whole = of("[la:es]\n[00:01.00]one\n[04:00.00]two\n[04:02.50]<04:02.50>word <04:03.00>by word\n[08:00.00]");
        let cut = |from, until: Option<u64>| part_of(&whole, DurationMs(from), until.map(DurationMs));
        let first = cut(0, Some(240_000)).unwrap();
        assert_eq!((first.body(), first.sync()), ("[00:01.000]one", LyricsSync::Line));
        let second = cut(240_000, Some(480_000)).unwrap();
        assert_eq!(second.body(), "[00:00.000]two\n[00:02.500]<00:02.500>word <00:03.000>by word");
        assert_eq!(second.language(), whole.language(), "it isn't said in the part");
        assert_eq!(cut(480_000, None), None, "nothing is sung there");
        assert_eq!(part_of(&of("just words"), DurationMs(0), None), None);
        let early = of("[offset:+1000]\n[04:00.50]soon");
        assert!(part_of(&early, DurationMs(240_000), None).is_none(), "shown sooner, it is the song before's");
    }

    #[test]
    fn untimed_ttml_is_plain_text() {
        let text = "<tt><body><p>One\n   line</p><p> </p><p>Two</p></body></tt>";
        assert_eq!(as_lrc(Sidecar::Ttml, text), "One line\nTwo");
        assert_eq!(version(Sidecar::Ttml, text).sync(), LyricsSync::None);
        for none in ["", "<tt></tt>", "not xml", "<p", "a < b"] {
            assert_eq!(as_lrc(Sidecar::Ttml, none), none);
        }
    }

    #[test]
    fn times_in_every_written_shape() {
        for (written, ms) in [
            ("9.5", Some(9_500)),
            ("1:02.05", Some(62_050)),
            ("00:01:02.1234", Some(62_123)),
            ("1.5m", Some(90_000)),
            ("250ms", Some(250)),
            ("12f", None),
            ("1:2:3:4", None),
            ("-1", None),
            (".", None),
            ("", None),
        ] {
            assert_eq!(ttml_time(written), ms, "{written:?}");
        }
    }
}
