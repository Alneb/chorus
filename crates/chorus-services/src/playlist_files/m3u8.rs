//! Extended M3U, UTF-8 (`.m3u8`, also read as `.m3u`): our own reader and writer (research/11:
//! the `m3u` crate drops comment lines, and with them our `#EXTCHORUS:` line).
//!
//! What we write, per entry:
//!
//! ```text
//! #EXTINF:312,Burial - Archangel
//! #EXTALB:Untrue
//! #EXTCHORUS:entry=<uuid>;recording=<uuid>;mbid=<uuid>;isrc=<isrc>
//! ../../Sync/Burial/Untrue/02.opus
//! ```
//!
//! An entry with nothing to play (unresolved, no URL) has no location line, which players skip;
//! its `#EXTCHORUS:` line ends with `;nolocation` so we still read it back as an entry.
//! Directives of other players are ignored on read (the DB is the truth; we rewrite the file).

use super::{Doc, DocEntry};

const CHORUS: &str = "#EXTCHORUS:";

/// Render a playlist.
pub fn write(doc: &Doc) -> String {
    let mut out = String::from("#EXTM3U\n");
    if let Some(t) = &doc.title {
        line(&mut out, &format!("#PLAYLIST:{}", one_line(t)));
    }
    for e in &doc.entries {
        let h = &e.hints;
        let secs = h.duration_ms.map_or(-1, |ms| i64::try_from(ms.div_ceil(1000)).unwrap_or(-1));
        let shown = match (&h.artist, &h.title) {
            (Some(a), Some(t)) => format!("{a} - {t}"),
            (None, Some(t)) => t.clone(),
            (Some(a), None) => a.clone(),
            (None, None) => String::new(),
        };
        line(&mut out, &format!("#EXTINF:{secs},{}", one_line(&shown)));
        if let Some(a) = &h.album {
            line(&mut out, &format!("#EXTALB:{}", one_line(a)));
        }
        let mut ids: Vec<String> = Vec::new();
        for (k, v) in
            [("entry", &e.entry_uuid), ("recording", &e.recording_uuid), ("mbid", &h.recording_mbid), ("isrc", &h.isrc)]
        {
            if let Some(v) = v {
                ids.push(format!("{k}={}", v.replace([';', '\n', '\r'], "")));
            }
        }
        if h.location.is_none() {
            ids.push("nolocation".into());
        }
        if !ids.is_empty() {
            line(&mut out, &format!("{CHORUS}{}", ids.join(";")));
        }
        if let Some(loc) = &h.location {
            out.push_str(&one_line(loc));
            out.push('\n');
        }
    }
    out
}

fn line(out: &mut String, s: &str) {
    out.push_str(s);
    out.push('\n');
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

/// Read a playlist. Never fails: a line we don't understand is skipped (a playlist from another
/// player is still read for what it has).
pub fn read(text: &str) -> Doc {
    let mut doc = Doc::default();
    let mut pending = DocEntry::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(t) = line.strip_prefix("#PLAYLIST:") {
            doc.title = Some(t.trim().to_owned()).filter(|t| !t.is_empty());
        } else if let Some(inf) = line.strip_prefix("#EXTINF:") {
            extinf(inf, &mut pending);
        } else if let Some(a) = line.strip_prefix("#EXTALB:") {
            pending.hints.album = Some(a.trim().to_owned()).filter(|a| !a.is_empty());
        } else if let Some(ids) = line.strip_prefix(CHORUS) {
            let mut no_location = false;
            for part in ids.split(';') {
                let (k, v) = part.split_once('=').unwrap_or((part, ""));
                let v = Some(v.trim().to_owned()).filter(|v| !v.is_empty());
                match k.trim() {
                    "entry" => pending.entry_uuid = v,
                    "recording" => pending.recording_uuid = v,
                    "mbid" => pending.hints.recording_mbid = v,
                    "isrc" => pending.hints.isrc = v,
                    "nolocation" => no_location = true,
                    _ => {}
                }
            }
            if no_location {
                doc.entries.push(std::mem::take(&mut pending));
            }
        } else if line.starts_with('#') {
            // Another player's directive, or a comment.
        } else {
            pending.hints.location = Some(line.to_owned());
            doc.entries.push(std::mem::take(&mut pending));
        }
    }
    doc
}

/// `"312"` or `"312.5"` seconds as milliseconds; `-1` (unknown) and 0 are `None`.
fn secs_to_ms(s: &str) -> Option<u64> {
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    let whole: u64 = whole.parse().ok()?;
    let frac: String = frac.chars().chain(std::iter::repeat('0')).take(3).collect();
    let ms: u64 = frac.parse().ok()?;
    whole.checked_mul(1000)?.checked_add(ms).filter(|ms| *ms > 0)
}

/// `#EXTINF:<secs>[ attributes],<Artist - Title>`. A leading ordinal (`40. La Raíz - …`, as
/// Spotify exporters number their lines) is not part of the artist.
fn extinf(inf: &str, e: &mut DocEntry) {
    let (head, shown) = inf.split_once(',').unwrap_or((inf, ""));
    e.hints.duration_ms = head.split_whitespace().next().and_then(secs_to_ms);
    let shown = strip_ordinal(shown.trim());
    match shown.split_once(" - ") {
        Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => {
            e.hints.artist = Some(a.trim().to_owned());
            e.hints.title = Some(t.trim().to_owned());
        }
        _ if !shown.is_empty() => e.hints.title = Some(shown.to_owned()),
        _ => {}
    }
}

/// `"40. La Raíz - x"` → `"La Raíz - x"`; only digits, a dot and a space, before more text.
fn strip_ordinal(s: &str) -> &str {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    match s[digits..].strip_prefix(". ") {
        Some(rest) if digits > 0 && !rest.trim().is_empty() => rest.trim_start(),
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::playlist::EntryHints;

    use super::*;

    fn entry(title: &str, loc: Option<&str>) -> DocEntry {
        DocEntry {
            hints: EntryHints {
                title: Some(title.into()),
                artist: Some("Burial".into()),
                album: Some("Untrue".into()),
                duration_ms: Some(312_000),
                isrc: Some("GBAAA0700001".into()),
                location: loc.map(str::to_owned),
                ..EntryHints::default()
            },
            entry_uuid: Some("01a25b6b-fb96-72aa-9273-b288f3ebb7f2".into()),
            recording_uuid: None,
        }
    }

    #[test]
    fn what_we_write_reads_back_the_same() {
        let doc = Doc {
            title: Some("Night bus".into()),
            identifier: None,
            entries: vec![entry("Archangel", Some("../../Sync/Burial/02.opus")), entry("Wish list", None)],
        };
        let text = write(&doc);
        assert!(text.starts_with("#EXTM3U\n#PLAYLIST:Night bus\n#EXTINF:312,Burial - Archangel\n"), "{text}");
        assert_eq!(read(&text), doc);
    }

    #[test]
    fn other_players_files_are_read_for_what_they_have() {
        let text = "\u{feff}#EXTM3U\r\n#EXTINF:-1 tvg-id=\"x\",Just A Title\r\n#EXTGRP:mine\r\nmusic/a.flac\r\n\r\nb.mp3\r\nhttps://example.org/c\r\n";
        let doc = read(text);
        let locs: Vec<_> = doc.entries.iter().map(|e| e.hints.location.as_deref().unwrap()).collect();
        assert_eq!(locs, ["music/a.flac", "b.mp3", "https://example.org/c"]);
        assert_eq!(doc.entries[0].hints.title.as_deref(), Some("Just A Title"));
        assert_eq!(doc.entries[0].hints.duration_ms, None, "-1 means unknown");
        assert_eq!(doc.entries[1].hints, EntryHints { location: Some("b.mp3".into()), ..EntryHints::default() });
    }

    /// The owner's Spotify exports number their lines: `#EXTINF:241, 40. La Raíz - A la Sombra…`.
    #[test]
    fn numbered_lines_lose_the_number() {
        let doc = read("#EXTM3U\n#EXTINF:241, 40. La Raíz - A la Sombra de la Sierra\na.ogg\n#EXTINF:1,1984\nb.ogg\n");
        assert_eq!(doc.entries[0].hints.artist.as_deref(), Some("La Raíz"));
        assert_eq!(doc.entries[1].hints.title.as_deref(), Some("1984"), "a title that is a number stays");
        assert_eq!(strip_ordinal("7. "), "7. ");
    }
}
