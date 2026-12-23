//! Lyrics for Subsonic apps (docs/design/LYRICS.md §7): OpenSubsonic `getLyricsBySongId` (the
//! `songLyrics` extension, versions 1 and 2) and classic `getLyrics?artist=&title=`. Both read the same
//! service and order as the native API.
//!
//! * An instrumental verdict is left out: Subsonic has no way to say it, and an empty list tells
//!   a player the same thing (show nothing).
//! * Version 2 is asked for with `enhanced=true`: what each version is (`kind`) and the time of each word
//!   (`cueLine`). Without it an app gets the words as sung only, or whatever there is if nobody has those.
//! * `lang` is `und` when unknown (the extension requires the field).
//! * `getLyrics` answers the best version of the best-ranked song whose title and artist match
//!   (case ignored), as plain text; no match, an empty `lyrics` element.

use axum::response::Response;
use chorus_domain::catalog::HiddenRows;
use chorus_domain::id::UserId;
use chorus_domain::lyrics::{Line, Lyrics, LyricsKind};
use chorus_services::Services;
use chorus_services::lyrics::ShownLyrics;
use chorus_services::model::TrackRow;
use serde::Serialize;

use crate::ids::SubsonicId;
use crate::response::{Format, SubsonicError, ok, to_value};
use crate::{Params, internal};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StructuredLyrics {
    display_artist: String,
    display_title: String,
    lang: String,
    offset: i64,
    synced: bool,
    line: Vec<LyricLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cue_line: Vec<CueLine>,
}

/// One line's words with their times.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct CueLine {
    /// Which `line` it is.
    index: usize,
    start: u64,
    value: String,
    cue: Vec<Cue>,
}

/// `byte_start` and `byte_end` (the last byte, not the one after) are places in the line's `value`.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Cue {
    start: u64,
    byte_start: usize,
    byte_end: usize,
    value: String,
}

/// A line's words, if they were timed and together are the line.
fn cue_line((index, line): (usize, &Line)) -> Option<CueLine> {
    let (mut at, mut cue) = (0, Vec::new());
    for w in line.words() {
        let rest = &line.text()[at..];
        // The last word may keep a space the line lost.
        let text = if rest.starts_with(w.text()) { w.text() } else { w.text().trim_end() };
        if !rest.starts_with(text) {
            return None;
        }
        if !text.is_empty() {
            cue.push(Cue { start: w.at().0, byte_start: at, byte_end: at + text.len() - 1, value: text.to_owned() });
        }
        at += text.len();
    }
    let start = cue.first()?.start;
    Some(CueLine { index, start, value: line.text().to_owned(), cue })
}

const fn kind(k: LyricsKind) -> &'static str {
    match k {
        LyricsKind::Original => "main",
        LyricsKind::Translation => "translation",
        LyricsKind::Romanised => "pronunciation",
    }
}

#[derive(Debug, Serialize)]
struct LyricLine {
    #[serde(skip_serializing_if = "Option::is_none")]
    start: Option<u64>,
    value: String,
}

fn structured(t: &TrackRow, s: &ShownLyrics, enhanced: bool) -> Option<StructuredLyrics> {
    let (synced, line) = match &s.lyrics {
        Lyrics::Synced(x) => {
            (true, x.lines().iter().map(|l| LyricLine { start: Some(l.at().0), value: l.text().to_owned() }).collect())
        }
        Lyrics::Plain(x) => (false, x.lines().iter().map(|l| LyricLine { start: None, value: l.clone() }).collect()),
        Lyrics::Instrumental => return None,
    };
    let cue_line = match &s.lyrics {
        Lyrics::Synced(x) if enhanced => x.lines().iter().enumerate().filter_map(cue_line).collect(),
        _ => Vec::new(),
    };
    Some(StructuredLyrics {
        display_artist: t.artist.clone(),
        display_title: t.title.clone(),
        lang: s.stored.language.as_ref().map_or_else(|| "und".to_owned(), ToString::to_string),
        offset: s.stored.offset_ms,
        synced,
        line,
        kind: enhanced.then(|| kind(s.stored.kind)),
        cue_line,
    })
}

/// The text of a version as one string: synced lines without their stamps.
fn plain_text(s: &ShownLyrics) -> Option<String> {
    match &s.lyrics {
        Lyrics::Synced(x) => Some(x.lines().iter().map(Line::text).collect::<Vec<_>>().join("\n")),
        Lyrics::Plain(x) => Some(x.lines().join("\n")),
        Lyrics::Instrumental => None,
    }
}

async fn versions(svc: Services<'_>, t: &TrackRow, user: Option<UserId>) -> Result<Vec<ShownLyrics>, SubsonicError> {
    svc.lyrics().of(t.recording, HiddenRows::Exclude, user).await.map_err(|e| internal(&e))
}

/// `getLyricsBySongId?id=&enhanced=`.
pub(crate) async fn by_song_id(
    svc: Services<'_>,
    user: Option<UserId>,
    p: &Params,
    f: Format,
) -> Result<Response, SubsonicError> {
    let Some(SubsonicId::Track(id)) = SubsonicId::find(svc, p.require("id")?).await.map_err(|e| internal(&e))? else {
        return Err(SubsonicError::not_found("song"));
    };
    let t = svc.library().track(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("song"))?;
    let enhanced = p.get("enhanced") == Some("true");
    let mut shown = versions(svc, &t, user).await?;
    let sung = |s: &ShownLyrics| s.stored.kind == LyricsKind::Original && !matches!(s.lyrics, Lyrics::Instrumental);
    if !enhanced && shown.iter().any(sung) {
        shown.retain(sung);
    }
    let list: Vec<StructuredLyrics> = shown.iter().filter_map(|s| structured(&t, s, enhanced)).collect();
    Ok(ok(f, Some("lyricsList"), Some(serde_json::json!({ "structuredLyrics": to_value(&list)? }))))
}

/// `getLyrics?artist=&title=`.
pub(crate) async fn by_name(
    svc: Services<'_>,
    search: &chorus_services::search::Search,
    user: Option<UserId>,
    p: &Params,
    f: Format,
) -> Result<Response, SubsonicError> {
    let (artist, title) = (p.get("artist").unwrap_or(""), p.get("title").unwrap_or(""));
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    let mut answer = serde_json::json!({});
    if !title.trim().is_empty() {
        let found = search.tracks(&format!("{artist} {title}"), 20, 0).await.map_err(|e| internal(&e))?;
        for t in found.iter().filter(|t| same(&t.title, title) && (artist.trim().is_empty() || same(&t.artist, artist)))
        {
            if let Some(text) = versions(svc, t, user).await?.iter().find_map(plain_text) {
                answer = serde_json::json!({ "artist": t.artist, "title": t.title, "value": text });
                break;
            }
        }
    }
    Ok(ok(f, Some("lyrics"), Some(answer)))
}

#[cfg(test)]
mod tests {
    use chorus_domain::lyrics::{LyricsSource, LyricsSync, Word, parse};
    use chorus_domain::time::{Position, UnixMs};
    use chorus_services::model::StoredLyrics;

    use super::*;

    fn shown(body: &str) -> ShownLyrics {
        ShownLyrics {
            stored: StoredLyrics {
                uuid: "u".into(),
                kind: LyricsKind::Original,
                language: None,
                source: LyricsSource::File,
                offset_ms: 0,
                body: body.into(),
                fetched_at: UnixMs(0),
            },
            lyrics: parse(body).lyrics.unwrap(),
            chosen: false,
        }
    }

    #[test]
    fn a_word_is_found_in_its_line_by_bytes() {
        let word = |ms, text: &str| Word::new(Position(ms), text);
        let line = Line::new(Position(900), "눈을 뜬", vec![word(1000, "눈을 "), word(1500, "뜬 ")]);
        let got = cue_line((3, &line)).unwrap();
        assert_eq!((got.index, got.start, got.value.as_str()), (3, 1000, "눈을 뜬"));
        let at: Vec<_> = got.cue.iter().map(|c| (c.start, c.byte_start, c.byte_end, c.value.as_str())).collect();
        assert_eq!(at, [(1000, 0, 6, "눈을 "), (1500, 7, 9, "뜬")]);
        assert_eq!(cue_line((0, &Line::new(Position(0), "other", vec![word(0, "words")]))), None);
        assert_eq!(cue_line((0, &Line::new(Position(0), "no words timed", Vec::new()))), None);
    }

    #[test]
    fn plain_text_drops_the_stamps_and_instrumental_is_nothing() {
        let s = shown("[00:01.00] a\n[00:02.00] b");
        assert_eq!(s.lyrics.sync(), LyricsSync::Line);
        assert_eq!(plain_text(&s).as_deref(), Some("a\nb"));
        assert_eq!(plain_text(&shown("[au: instrumental]")), None);
    }
}
