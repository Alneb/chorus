//! XSPF through the `xspf` crate (research/11), mapped onto our [`Doc`].
//!
//! Per track: `location` (a relative path, then the remote URL), `identifier` = the MusicBrainz
//! recording URL, `title`/`creator`/`album`/`duration`, and our ids as `<meta>` with chorus
//! `rel` URIs (simpler than a nested `<extension>`, and still plain XSPF that every reader skips).
//! The ISRC is a `<meta>` too: research/09 found no settled ISRC URN for `identifier`.

use super::{Doc, DocEntry, mbid_from_identifier};

const REL_ENTRY: &str = "https://chorus.invalid/ns/entry";
const REL_RECORDING: &str = "https://chorus.invalid/ns/recording";
const REL_ISRC: &str = "https://chorus.invalid/ns/isrc";
/// The stream the location names (`provider:id`).
const REL_REMOTE: &str = "https://chorus.invalid/ns/remote";

/// Render a playlist (pretty-printed: people diff these files).
pub fn write(doc: &Doc) -> String {
    let mut p = xspf::Playlist::default();
    p.title.clone_from(&doc.title);
    p.identifier.clone_from(&doc.identifier);
    for e in &doc.entries {
        let h = &e.hints;
        let mut t = xspf::Track::default();
        t.location.extend(h.location.iter().cloned());
        t.identifier.extend(h.recording_mbid.iter().map(|m| format!("https://musicbrainz.org/recording/{m}")));
        t.title.clone_from(&h.title);
        t.creator.clone_from(&h.artist);
        t.album.clone_from(&h.album);
        t.duration = h.duration_ms;
        let remote = e.remote.as_ref().map(ToString::to_string);
        for (rel, v) in
            [(REL_ENTRY, &e.entry_uuid), (REL_RECORDING, &e.recording_uuid), (REL_ISRC, &h.isrc), (REL_REMOTE, &remote)]
        {
            if let Some(v) = v {
                t.meta.push(xspf::Meta { rel: rel.to_owned(), content: v.clone() });
            }
        }
        p.track_list.push(t);
    }
    p.to_string_pretty("  ")
}

/// Read a playlist; `None` when it isn't XSPF.
pub fn read(bytes: &[u8]) -> Option<Doc> {
    let p = xspf::Playlist::read_from(bytes).ok()?;
    let entries = p
        .track_list
        .into_iter()
        .map(|t| {
            let mut e = DocEntry::default();
            let meta = |rel: &str| t.meta.iter().find(|m| m.rel == rel).map(|m| m.content.trim().to_owned());
            e.entry_uuid = meta(REL_ENTRY);
            e.recording_uuid = meta(REL_RECORDING);
            e.hints.isrc = meta(REL_ISRC);
            e.remote = meta(REL_REMOTE).and_then(|r| r.parse().ok());
            e.hints.location = t.location.first().cloned();
            e.hints.recording_mbid = t.identifier.iter().find_map(|i| mbid_from_identifier(i));
            e.hints.title = t.title;
            e.hints.artist = t.creator;
            e.hints.album = t.album;
            e.hints.duration_ms = t.duration.filter(|d| *d > 0);
            e
        })
        .collect();
    Some(Doc { title: p.title, identifier: p.identifier, entries })
}

#[cfg(test)]
mod tests {
    use chorus_domain::playlist::EntryHints;

    use super::*;

    #[test]
    fn what_we_write_reads_back_the_same() {
        let doc = Doc {
            title: Some("Night bus & <friends>".into()),
            identifier: Some("https://listenbrainz.org/playlist/x".into()),
            entries: vec![
                DocEntry {
                    hints: EntryHints {
                        title: Some("Archangel".into()),
                        artist: Some("Burial".into()),
                        album: Some("Untrue".into()),
                        duration_ms: Some(238_000),
                        recording_mbid: Some("3a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d".into()),
                        isrc: Some("GBAAA0700001".into()),
                        location: Some("../../Sync/Burial/02 Archangel.opus".into()),
                    },
                    entry_uuid: Some("01a25b6b-fb96-72aa-9273-b288f3ebb7f2".into()),
                    recording_uuid: Some("01a25b6b-fb96-72aa-9273-b288f3ebb7f3".into()),
                    remote: "ytmusic:4IJI6soiQhI".parse().ok(),
                    added_at: None,
                },
                DocEntry {
                    hints: EntryHints { title: Some("Unknown thing".into()), ..EntryHints::default() },
                    ..DocEntry::default()
                },
            ],
        };
        let text = write(&doc);
        assert!(text.contains("<identifier>https://musicbrainz.org/recording/3a3b1d4e"), "{text}");
        assert_eq!(read(text.as_bytes()), Some(doc));
        assert_eq!(read(b"#EXTM3U\n"), None);
    }
}
