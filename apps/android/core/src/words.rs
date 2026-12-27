//! A song's words, as the screen that follows them draws them.

use chorus_client_core::lyrics::{self, LEAD_MS};
use chorus_domain::lyrics::{Lyrics, LyricsKind, LyricsSource};
use chorus_wire::lyrics::{LyricsDto, LyricsList};

use crate::views::{Sung, Version, Words};

/// "Translation (es), from LRCLIB".
fn named(v: &LyricsDto) -> String {
    let kind = match v.kind {
        LyricsKind::Original => "Original",
        LyricsKind::Translation => "Translation",
        LyricsKind::Romanised => "In Latin letters",
    };
    let from = match v.source {
        LyricsSource::File => "the file beside the song",
        LyricsSource::Embedded => "the song’s file",
        LyricsSource::Lrclib => "LRCLIB",
        LyricsSource::Bandcamp => "Bandcamp",
        LyricsSource::Musixmatch => "Musixmatch",
        LyricsSource::Genius => "Genius",
        LyricsSource::Netease => "NetEase",
        LyricsSource::Qq => "QQ Music",
        LyricsSource::User => "you",
    };
    let language = v.language.as_ref().map(|l| format!(" ({l})")).unwrap_or_default();
    format!("{kind}{language}, from {from}")
}

/// The best words there are; `None` when nobody has any.
pub fn of(list: &LyricsList) -> Option<Words> {
    let (words, offset) = lyrics::best(list)?;
    let lines = match &words {
        Lyrics::Instrumental => Vec::new(),
        Lyrics::Plain(p) => p.lines().iter().map(|l| Sung { text: l.clone(), from_ms: None, seek_ms: None }).collect(),
        Lyrics::Synced(s) => {
            let line = |(i, l): (usize, &chorus_domain::lyrics::Line)| {
                let at = lyrics::line_start(&words, offset, i).map(|at| at.0);
                Sung {
                    text: l.text().to_owned(),
                    from_ms: at.map(|at| at.saturating_sub(LEAD_MS.unsigned_abs())),
                    seek_ms: at,
                }
            };
            s.lines().iter().enumerate().map(line).collect()
        }
    };
    // The one shown is the first that can be read.
    let shown = list.versions.iter().skip_while(|v| v.content.to_lyrics().is_none());
    let version = |v: &LyricsDto| Version { id: v.id.clone(), name: named(v), moved_ms: v.offset_ms, chosen: v.first };
    Some(Words {
        instrumental: matches!(words, Lyrics::Instrumental),
        lines,
        latin: lyrics::own_latin(list),
        versions: shown.map(version).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(content: &serde_json::Value, offset: i64) -> LyricsList {
        let id = "01a283d6-c9cb-751b-b04c-4a70347e3644";
        let version = serde_json::json!({
            "id": id, "kind": "original", "source": "file", "language": null, "offset_ms": offset, "content": content,
        });
        serde_json::from_value(serde_json::json!({"recording": id, "versions": [version]})).unwrap()
    }

    #[test]
    fn a_line_lights_up_a_moment_before_it_is_sung_and_a_tap_goes_to_it() {
        let content = serde_json::json!({"type": "synced", "lines": [
            {"at_ms": 100, "text": "One"}, {"at_ms": 4000, "text": "Two"},
        ]});
        let words = of(&list(&content, 500)).unwrap();
        let times: Vec<_> = words.lines.iter().map(|l| (l.text.as_str(), l.from_ms, l.seek_ms)).collect();
        assert_eq!(times, [("One", Some(0), Some(0)), ("Two", Some(3300), Some(3500))]);
        assert_eq!(
            (words.versions[0].moved_ms, &*words.versions[0].name),
            (500, "Original, from the file beside the song")
        );
    }

    #[test]
    fn words_without_times_and_songs_without_words() {
        let plain = of(&list(&serde_json::json!({"type": "plain", "lines": ["a", "b"]}), 0)).unwrap();
        assert!(!plain.instrumental && plain.lines.len() == 2 && plain.lines[0].from_ms.is_none());
        assert!(plain.latin.is_empty(), "no romanised version");
        assert!(of(&list(&serde_json::json!({"type": "instrumental"}), 0)).unwrap().instrumental);
        let mut none = list(&serde_json::json!({"type": "instrumental"}), 0);
        none.versions.clear();
        assert_eq!(of(&none), None);
    }
}
