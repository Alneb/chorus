//! The journals as lines a UI shows [G-132]: a person's own changes (likes, ratings, stars,
//! hides), the library's history and the review inbox. Names come from the mirror, so the lines
//! read offline too; a thing the mirror doesn't hold reads as its kind ("a song").
//!
//! Pure builders take a [`Names`] lookup; [`names_for`] fills one from the mirror for a page of
//! entries in one pass (every UI shows the same words).

use std::collections::HashMap;

use chorus_domain::curation::{ActorKind, EventKind, ReviewKind};
use chorus_domain::identity::Evidence;
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_wire::curation::{EventDto, LibraryRef, ReviewDto, SideDto};
use chorus_wire::per_user::{MarkDto, MarkEventDto, TargetRef};
use serde_json::Value;

use crate::mirror::{DocKey, Mirror, MirrorError};

/// Display names by mirror key ("“Untrue”", "Burial").
pub type Names = HashMap<DocKey, String>;

/// The mirror key of a library thing; `None` for a genre, which has no document of its own.
pub const fn key_of(r: LibraryRef) -> Option<DocKey> {
    match r {
        LibraryRef::Artist(id) => Some(DocKey::Artist(id)),
        LibraryRef::ReleaseGroup(id) => Some(DocKey::Group(id)),
        LibraryRef::Release(id) => Some(DocKey::Edition(id)),
        LibraryRef::Recording(id) => Some(DocKey::Recording(id)),
        LibraryRef::Genre(_) => None,
    }
}

/// The mirror key of a mark's target.
pub const fn target_key(t: TargetRef) -> DocKey {
    match t {
        TargetRef::Recording(id) => DocKey::Recording(id),
        TargetRef::ReleaseGroup(id) => DocKey::Group(id),
        TargetRef::Artist(id) => DocKey::Artist(id),
    }
}

/// Every key these entries name, so one read fills [`Names`].
pub fn keys(marks: &[MarkEventDto], events: &[EventDto]) -> Vec<DocKey> {
    let mut out = Vec::new();
    for m in marks {
        match &m.mark {
            Some(MarkDto::Like { recording, .. }) => out.push(DocKey::Recording(*recording)),
            Some(MarkDto::Star { target, .. } | MarkDto::Rating { target, .. } | MarkDto::Exclusion { target, .. }) => {
                out.push(target_key(*target));
            }
            None => {}
        }
    }
    for e in events {
        out.extend(e.from.into_iter().chain(e.into).filter_map(key_of));
    }
    out
}

/// The names of `keys` the mirror holds: an artist's name, anything else's title in quotes.
pub async fn names_for(mirror: &Mirror, keys: Vec<DocKey>) -> Result<Names, MirrorError> {
    let mut out = Names::new();
    for key in keys {
        if out.contains_key(&key) {
            continue;
        }
        if let Some(doc) = mirror.get::<Value>(key).await? {
            let field = if matches!(key, DocKey::Artist(_)) { "name" } else { "title" };
            if let Some(n) = text_in(&doc, field) {
                let n = if field == "name" { n.to_owned() } else { format!("\u{201c}{n}\u{201d}") };
                out.insert(key, n);
            }
        }
    }
    Ok(out)
}

/// `field` of a mirror document, at its top or one object down (a page wraps its entity:
/// `{"edition": {"title": …}, "tracks": …}`).
fn text_in<'a>(doc: &'a Value, field: &str) -> Option<&'a str> {
    doc[field].as_str().or_else(|| doc.as_object()?.values().find_map(|v| v.get(field)?.as_str()))
}

fn name(names: &Names, key: DocKey) -> String {
    names.get(&key).cloned().unwrap_or_else(|| {
        match key {
            DocKey::Artist(_) => "an artist",
            DocKey::Group(_) => "an album",
            DocKey::Edition(_) => "an edition",
            _ => "a song",
        }
        .to_owned()
    })
}

fn stars(s: Stars) -> String {
    "\u{2605}".repeat(usize::from(s.get()))
}

/// What was kept out of where, or let back in.
const fn kept_from(scope: ExclusionScope, on: bool) -> &'static str {
    match (scope, on) {
        (ExclusionScope::ShuffleRadio, true) => "kept out of shuffle:",
        (ExclusionScope::ShuffleRadio, false) => "back in shuffle:",
        (ExclusionScope::Recommendations, true) => "never suggested again:",
        (ExclusionScope::Recommendations, false) => "suggested again:",
        (ExclusionScope::ReleaseRadar, true) => "kept out of the new releases:",
        (ExclusionScope::ReleaseRadar, false) => "back in the new releases:",
    }
}

/// "loved “Archangel”", "rated “Untrue” ★★★★", "kept out of shuffle: Burial"; "(undone)" when it was,
/// "(undo)" when it took another back. The web says the same (`Marks.svelte`).
pub fn mark_line(m: &MarkEventDto, names: &Names) -> String {
    let what = match &m.mark {
        Some(MarkDto::Like { recording, before, after }) => {
            let verb = match (after, before) {
                (Some(Feeling::Love), _) => "loved",
                (Some(Feeling::Hate), _) => "hated",
                (None, Some(Feeling::Hate)) => "no longer hated:",
                (None, _) => "no longer loved:",
            };
            format!("{verb} {}", name(names, DocKey::Recording(*recording)))
        }
        Some(MarkDto::Star { target, on }) => {
            format!("{} {}", if *on { "loved" } else { "no longer loved:" }, name(names, target_key(*target)))
        }
        Some(MarkDto::Rating { target, after, .. }) => {
            let what = name(names, target_key(*target));
            after.map_or_else(|| format!("took the rating off {what}"), |s| format!("rated {what} {}", stars(s)))
        }
        Some(MarkDto::Exclusion { scope, target, on }) => {
            format!("{} {}", kept_from(*scope, *on), name(names, target_key(*target)))
        }
        None => "a change".to_owned(),
    };
    told(m, &what)
}

/// `what` was done, taken back, or takes something back.
fn told(m: &MarkEventDto, what: &str) -> String {
    let undo = if m.undoes.is_some() { " (undo)" } else { "" };
    let undone = if m.undone_by.is_some() { " (undone)" } else { "" };
    format!("{what}{undo}{undone}")
}

/// How far apart the two halves of one press are written, at most.
const TOGETHER_MS: i64 = 10_000;

/// Whether `a` and `b` are the two halves of refusing an artist (or of taking that back): never
/// suggested, and out of shuffles. One half taken back alone is told apart again.
fn halves(a: &MarkEventDto, b: &MarkEventDto) -> bool {
    let (
        Some(MarkDto::Exclusion { scope, target: TargetRef::Artist(artist), on }),
        Some(MarkDto::Exclusion { scope: other_scope, target: TargetRef::Artist(other_artist), on: other_on }),
    ) = (&a.mark, &b.mark)
    else {
        return false;
    };
    let alike = a.undone_by.is_some() == b.undone_by.is_some() && a.undoes.is_some() == b.undoes.is_some();
    scope != other_scope && artist == other_artist && on == other_on && alike && (a.at.0 - b.at.0).abs() <= TOGETHER_MS
}

/// The changes (newest first) as a person made them: each with its other half when it was made as two.
pub fn marks_joined(events: &[MarkEventDto]) -> Vec<(&MarkEventDto, Option<&MarkEventDto>)> {
    let mut out: Vec<(&MarkEventDto, Option<&MarkEventDto>)> = Vec::with_capacity(events.len());
    for e in events {
        match out.last_mut() {
            Some((newer, twin @ None)) if halves(newer, e) => *twin = Some(e),
            _ => out.push((e, None)),
        }
    }
    out
}

/// The line of a refused artist, from either half: "no more of Burial".
pub fn refusal_line(m: &MarkEventDto, names: &Names) -> String {
    match &m.mark {
        Some(MarkDto::Exclusion { target, on, .. }) => {
            let verb = if *on { "no more of" } else { "playing again:" };
            told(m, &format!("{verb} {}", name(names, target_key(*target))))
        }
        _ => mark_line(m, names),
    }
}

/// One line per event: "merged “Untrue (Deluxe)” into “Untrue” · the scan · 97 %", "changed a
/// field of “Untrue” · ana (undone)"; an undo names what it undid when that is on the page too.
pub fn event_lines(events: &[EventDto], names: &Names) -> Vec<String> {
    let called = |r: LibraryRef| key_of(r).map_or_else(|| "a genre".to_owned(), |key| name(names, key));
    let what = |e: &EventDto| match (e.kind, e.from, e.into) {
        (EventKind::Merge, Some(f), Some(i)) => {
            format!("merged {} into {}", called(f), called(i))
        }
        (kind, _, Some(t)) | (kind, Some(t), None) => format!("{} {}", kind_phrase(kind), called(t)),
        (kind, None, None) => kind_phrase(kind).to_owned(),
    };
    events
        .iter()
        .map(|e| {
            let did = match e.undoes {
                Some(u) => events
                    .iter()
                    .find(|x| x.id == u)
                    .map_or_else(|| "undid an earlier change".to_owned(), |undone| format!("undid: {}", what(undone))),
                None => what(e),
            };
            let who = e.actor_name.clone().unwrap_or_else(|| actor_word(e.actor).to_owned());
            let sure = e.confidence.map(|c| format!(" · {:.0} %", c * 100.0)).unwrap_or_default();
            let undone = if e.undone_by.is_some() { " (undone)" } else { "" };
            format!("{did} · {who}{sure}{undone}")
        })
        .collect()
}

/// What an event of this kind did to the thing named after it.
const fn kind_phrase(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Merge => "merged",
        EventKind::Split => "split apart",
        EventKind::Rename => "renamed",
        EventKind::Relink => "relinked",
        EventKind::TagWrite => "wrote the tags of",
        EventKind::SetOverride => "changed a field of",
        EventKind::RelationAdd => "related",
        EventKind::RelationRemove => "unrelated",
        EventKind::CopyRetire => "retired a copy of",
        EventKind::CopyAdd => "added a copy of",
        EventKind::CreditRule => "set a credit rule for",
        EventKind::Mark => "marked",
        EventKind::Setting => "changed a setting",
        EventKind::LibraryDir => "changed a library folder",
        EventKind::FileMove => "moved a file of",
        EventKind::Acquire => "fetched",
        EventKind::Playlist => "edited a playlist",
        EventKind::Separate => "separated part of",
        EventKind::LinkSource => "linked or unlinked a source of",
    }
}

const fn actor_word(a: ActorKind) -> &'static str {
    match a {
        ActorKind::Scan => "the scan",
        ActorKind::Auto => "the rules",
        ActorKind::User => "a person",
        ActorKind::Provider => "a provider",
    }
}

/// "same song? “Archangel” — Burial · 2007 ⇄ “Archangel (Remastered)” — Burial · 87 % · same ISRC".
pub fn review_line(r: &ReviewDto) -> String {
    let question = match r.kind {
        ReviewKind::MergeRecordings => "same song?",
        ReviewKind::MergeReleases => "same edition?",
        ReviewKind::GroupEditions => "editions of one album?",
        ReviewKind::MergeArtists => "same artist?",
        ReviewKind::MatchMb => "this MusicBrainz release?",
        ReviewKind::IdentifyFile => "is it this song?",
    };
    let proposed = r.candidates.first().map(|c| {
        let by = c.artist.as_deref().map(|a| format!(" \u{2014} {a}")).unwrap_or_default();
        format!(" \u{2192} \u{201c}{}\u{201d}{by}", c.title.as_deref().unwrap_or("untitled"))
    });
    let proposed = proposed.unwrap_or_default();
    let sure = r.confidence.map(|c| format!(" · {:.0} %", c * 100.0)).unwrap_or_default();
    let why = r.evidence.first().map(|e| format!(" · {}", evidence_word(e))).unwrap_or_default();
    format!("{question} {}{proposed}{sure}{why}", sides(&r.sides))
}

fn sides(sides: &[SideDto]) -> String {
    let side = |s: &SideDto| match &s.now {
        Some(f) => {
            let by = f.artist.as_deref().map(|a| format!(" \u{2014} {a}")).unwrap_or_default();
            let year = f.year.map(|y| format!(" \u{b7} {y}")).unwrap_or_default();
            format!("\u{201c}{}\u{201d}{by}{year}", f.title)
        }
        None => "(gone)".to_owned(),
    };
    sides.iter().map(side).collect::<Vec<_>>().join(" \u{21c4} ")
}

/// A short reason (the server's full wording is the rules' `describe`; this crate stays lean).
fn evidence_word(e: &Evidence) -> String {
    match e {
        Evidence::Mbid { .. } => "same MusicBrainz id".to_owned(),
        Evidence::Isrc { .. } => "same ISRC".to_owned(),
        Evidence::Text { .. } => "same artists and title".to_owned(),
        Evidence::SharedRecordings { count } => format!("{count} shared songs"),
        Evidence::SameFolder { .. } => "same folder".to_owned(),
        Evidence::Barcode { .. } => "same barcode".to_owned(),
        Evidence::Claim { source, .. } => format!("{source}'s value"),
        _ => e.phrase().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_domain::id::{ArtistUid, EventUid, RecordingUid, ReleaseGroupUid};
    use chorus_domain::time::UnixMs;

    fn uid<T: std::str::FromStr>(n: u8) -> T
    where
        T::Err: std::fmt::Debug,
    {
        format!("00000000-0000-7000-8000-0000000000{n:02}").parse().unwrap()
    }

    fn mark(mark: MarkDto) -> MarkEventDto {
        MarkEventDto { id: uid::<EventUid>(1), at: UnixMs(0), mark: Some(mark), undoes: None, undone_by: None }
    }

    #[test]
    fn marks_read_as_what_the_person_did() {
        let (song, album, artist) = (uid::<RecordingUid>(2), uid::<ReleaseGroupUid>(3), uid::<ArtistUid>(4));
        let names: Names = [
            (DocKey::Recording(song), "\u{201c}Archangel\u{201d}".to_owned()),
            (DocKey::Artist(artist), "Burial".into()),
        ]
        .into_iter()
        .collect();
        let love = mark(MarkDto::Like { recording: song, before: None, after: Some(Feeling::Love) });
        assert_eq!(mark_line(&love, &names), "loved \u{201c}Archangel\u{201d}");
        for (before, says) in [(Feeling::Love, "loved"), (Feeling::Hate, "hated")] {
            let back = mark(MarkDto::Like { recording: song, before: Some(before), after: None });
            assert_eq!(mark_line(&back, &names), format!("no longer {says}: \u{201c}Archangel\u{201d}"));
        }
        let rate = mark(MarkDto::Rating { target: TargetRef::ReleaseGroup(album), before: None, after: Stars::new(4) });
        assert_eq!(
            mark_line(&rate, &names),
            "rated an album \u{2605}\u{2605}\u{2605}\u{2605}",
            "not in the mirror: its kind"
        );
        let mut hide = mark(MarkDto::Exclusion {
            scope: ExclusionScope::ShuffleRadio,
            target: TargetRef::Artist(artist),
            on: true,
        });
        hide.undone_by = Some(uid(9));
        assert_eq!(mark_line(&hide, &names), "kept out of shuffle: Burial (undone)");
        let star = MarkEventDto {
            undoes: Some(uid(9)),
            ..mark(MarkDto::Star { target: TargetRef::Artist(artist), on: false })
        };
        assert_eq!(mark_line(&star, &names), "no longer loved: Burial (undo)");
        let off = mark(MarkDto::Rating { target: TargetRef::Artist(artist), before: Stars::new(4), after: None });
        assert_eq!(mark_line(&off, &names), "took the rating off Burial");
    }

    #[test]
    fn an_artist_refused_is_one_line() {
        let artist = uid::<ArtistUid>(4);
        let names: Names = [(DocKey::Artist(artist), "Burial".to_owned())].into_iter().collect();
        let half = |scope, at| MarkEventDto {
            at: UnixMs(at),
            ..mark(MarkDto::Exclusion { scope, target: TargetRef::Artist(artist), on: true })
        };
        let twins = |a: &MarkEventDto, b: &MarkEventDto| marks_joined(&[a.clone(), b.clone()]).len() == 1;
        let (hid, never) = (half(ExclusionScope::ShuffleRadio, 1_100), half(ExclusionScope::Recommendations, 1_000));
        assert!(twins(&hid, &never));
        assert!(!twins(&hid, &hid), "the same half twice");
        assert!(!twins(&half(ExclusionScope::ShuffleRadio, 60_000), &never), "a minute later");
        let back = |m: &MarkEventDto| MarkEventDto { undone_by: Some(uid(9)), ..m.clone() };
        assert!(!twins(&back(&hid), &never), "one half was taken back alone");
        assert!(twins(&back(&hid), &back(&never)));
        assert_eq!(refusal_line(&hid, &names), "no more of Burial");
    }

    #[test]
    fn an_undo_names_what_it_undid() {
        let edition = uid::<chorus_domain::id::ReleaseUid>(5);
        let names: Names = [(DocKey::Edition(edition), "\u{201c}Untrue\u{201d}".to_owned())].into_iter().collect();
        let event = |id: u8, kind, undoes, undone_by| EventDto {
            id: uid(id),
            at: UnixMs(0),
            actor: ActorKind::User,
            actor_name: Some("ana".into()),
            kind,
            from: Some(LibraryRef::Release(edition)),
            into: None,
            undoes,
            undone_by,
            evidence: vec![],
            confidence: None,
            scorer: None,
            undoable: true,
        };
        let page =
            [event(2, EventKind::Split, Some(uid(1)), None), event(1, EventKind::LinkSource, None, Some(uid(2)))];
        assert_eq!(
            event_lines(&page, &names),
            [
                "undid: linked or unlinked a source of \u{201c}Untrue\u{201d} · ana",
                "linked or unlinked a source of \u{201c}Untrue\u{201d} · ana (undone)"
            ]
        );
        let genre = LibraryRef::Genre(uid(6));
        let renamed = EventDto { from: Some(genre), ..event(3, EventKind::Rename, None, None) };
        assert!(keys(&[], std::slice::from_ref(&renamed)).is_empty(), "no document to look up");
        assert_eq!(event_lines(&[renamed], &names), ["renamed a genre · ana"]);
        let doc = serde_json::json!({"edition": {"title": "Untrue"}, "tracks": []});
        assert_eq!(text_in(&doc, "title"), Some("Untrue"), "a page wraps its entity");
    }
}
