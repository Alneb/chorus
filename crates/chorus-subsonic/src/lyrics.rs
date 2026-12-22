//! Lyrics for Subsonic apps (docs/design/LYRICS.md §7): OpenSubsonic `getLyricsBySongId` (the
//! `songLyrics` extension, version 1) and classic `getLyrics?artist=&title=`. Both read the same
//! service and order as the native API.
//!
//! * An instrumental verdict is left out: Subsonic has no way to say it, and an empty list tells
//!   a player the same thing (show nothing).
//! * `lang` is `und` when unknown (the extension requires the field).
//! * `getLyrics` answers the best version of the best-ranked song whose title and artist match
//!   (case ignored), as plain text; no match, an empty `lyrics` element.

use axum::response::Response;
use chorus_domain::catalog::HiddenRows;
use chorus_domain::id::UserId;
use chorus_domain::lyrics::Lyrics;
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
}

#[derive(Debug, Serialize)]
struct LyricLine {
    #[serde(skip_serializing_if = "Option::is_none")]
    start: Option<u64>,
    value: String,
}

fn structured(t: &TrackRow, s: &ShownLyrics) -> Option<StructuredLyrics> {
    let (synced, line) = match &s.lyrics {
        Lyrics::Synced(x) => {
            (true, x.lines().iter().map(|l| LyricLine { start: Some(l.at().0), value: l.text().to_owned() }).collect())
        }
        Lyrics::Plain(x) => (false, x.lines().iter().map(|l| LyricLine { start: None, value: l.clone() }).collect()),
        Lyrics::Instrumental => return None,
    };
    Some(StructuredLyrics {
        display_artist: t.artist.clone(),
        display_title: t.title.clone(),
        lang: s.stored.language.as_ref().map_or_else(|| "und".to_owned(), ToString::to_string),
        offset: s.stored.offset_ms,
        synced,
        line,
    })
}

/// The text of a version as one string: synced lines without their stamps.
fn plain_text(s: &ShownLyrics) -> Option<String> {
    match &s.lyrics {
        Lyrics::Synced(x) => {
            Some(x.lines().iter().map(chorus_domain::lyrics::Line::text).collect::<Vec<_>>().join("\n"))
        }
        Lyrics::Plain(x) => Some(x.lines().join("\n")),
        Lyrics::Instrumental => None,
    }
}

async fn versions(svc: Services<'_>, t: &TrackRow, user: Option<UserId>) -> Result<Vec<ShownLyrics>, SubsonicError> {
    svc.lyrics().of(t.recording, HiddenRows::Exclude, user).await.map_err(|e| internal(&e))
}

/// `getLyricsBySongId?id=`.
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
    let list: Vec<StructuredLyrics> = versions(svc, &t, user).await?.iter().filter_map(|s| structured(&t, s)).collect();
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
    use chorus_domain::lyrics::{LyricsKind, LyricsSource, LyricsSync, parse};
    use chorus_domain::time::UnixMs;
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
    fn plain_text_drops_the_stamps_and_instrumental_is_nothing() {
        let s = shown("[00:01.00] a\n[00:02.00] b");
        assert_eq!(s.lyrics.sync(), LyricsSync::Line);
        assert_eq!(plain_text(&s).as_deref(), Some("a\nb"));
        assert_eq!(plain_text(&shown("[au: instrumental]")), None);
    }
}
