//! Pages a client explores the library with (TUI.md §Exploring; owner, session 010: Settings,
//! then Exploring): an **artist page** (discography grouped by kind, each album's editions), an
//! **album page** (its editions, the shown edition's tracks by disc, a track's copies: the
//! format selector) and a **playlist page** (every entry, matched or not). All read the mirror,
//! so they work offline; the grouping and labels are pure functions with tests.

use chorus_domain::asset::{CopyStatus, Provenance, Service};
use chorus_domain::id::{
    ArtistUid, PlaylistEntryUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid,
};
use chorus_domain::release::{PrimaryType, SecondaryType};
use chorus_wire::catalog::{CopyDto, EditionDto, ReleaseGroupDto};
use chorus_wire::playlists::{EntryDto, MemberDto, PlaylistEditDto, PlaylistEditOp};

use crate::details::{self, Fact};
use crate::format::{clock, credit};
use crate::mirror::Mirror;
use crate::reads::{ReadError, Reads};

/// A discography section, in the order an artist page lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Album,
    Ep,
    Single,
    Live,
    Compilation,
    Soundtrack,
    Remix,
    Other,
}

impl Kind {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Album => "Albums",
            Self::Ep => "EPs",
            Self::Single => "Singles",
            Self::Live => "Live",
            Self::Compilation => "Compilations",
            Self::Soundtrack => "Soundtracks",
            Self::Remix => "Remixes",
            Self::Other => "Other",
        }
    }

    /// A secondary type names what the release *is* (a live album is "Live", not "Albums").
    pub fn of(primary: Option<PrimaryType>, secondary: &[SecondaryType]) -> Self {
        for s in secondary {
            match s {
                SecondaryType::Live => return Self::Live,
                SecondaryType::Compilation | SecondaryType::DjMix | SecondaryType::Mixtape => return Self::Compilation,
                SecondaryType::Soundtrack => return Self::Soundtrack,
                SecondaryType::Remix => return Self::Remix,
                SecondaryType::Spokenword
                | SecondaryType::Interview
                | SecondaryType::Audiobook
                | SecondaryType::AudioDrama
                | SecondaryType::Demo
                | SecondaryType::FieldRecording => {}
            }
        }
        match primary {
            None | Some(PrimaryType::Album) => Self::Album,
            Some(PrimaryType::Ep) => Self::Ep,
            Some(PrimaryType::Single) => Self::Single,
            Some(PrimaryType::Broadcast | PrimaryType::Other) => Self::Other,
        }
    }
}

/// One album on an artist page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumRow {
    pub id: ReleaseGroupUid,
    pub title: String,
    pub year: Option<i32>,
    pub editions: u32,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub kind: Kind,
    /// Newest first.
    pub albums: Vec<AlbumRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistPage {
    pub id: ArtistUid,
    pub name: String,
    pub disambiguation: Option<String>,
    pub sections: Vec<Section>,
    /// Related artists, as one line each ("member of Godspeed You! Black Emperor").
    pub related: Vec<(ArtistUid, String)>,
    /// Kind, names, ids, every relation with dates and source ([`details::artist_facts`]).
    pub about: Vec<Fact>,
}

/// Group a discography: sections in [`Kind`] order, albums newest first (undated last).
pub fn discography(groups: &[ReleaseGroupDto]) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    for g in groups {
        let kind = Kind::of(g.primary_type, &g.secondary_types);
        let row =
            AlbumRow { id: g.id, title: g.title.clone(), year: g.first_year, editions: g.editions, hidden: g.hidden };
        match sections.iter_mut().find(|s| s.kind == kind) {
            Some(s) => s.albums.push(row),
            None => sections.push(Section { kind, albums: vec![row] }),
        }
    }
    sections.sort_by_key(|s| s.kind);
    for s in &mut sections {
        s.albums
            .sort_by(|a, b| b.year.unwrap_or(i32::MIN).cmp(&a.year.unwrap_or(i32::MIN)).then(a.title.cmp(&b.title)));
    }
    sections
}

pub async fn artist_page(mirror: &Mirror, id: ArtistUid) -> Result<ArtistPage, ReadError> {
    let p = mirror.artist_profile(id).await?;
    let related = p
        .relations
        .iter()
        .map(|r| {
            let kind = r.kind.as_str().replace('_', " ");
            let line = if r.outgoing { format!("{kind} {}", r.name) } else { format!("{} · {kind}", r.name) };
            (r.artist, line)
        })
        .collect();
    let about = details::artist_facts(&p);
    Ok(ArtistPage {
        id,
        name: p.name,
        disambiguation: p.disambiguation,
        sections: discography(&p.groups),
        related,
        about,
    })
}

/// One edition in an album page's picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditionRow {
    pub id: ReleaseUid,
    /// "2011 · Deluxe · CD · GB" (what tells it apart).
    pub label: String,
    pub is_default: bool,
    pub hidden: bool,
}

/// The edition picker's line: date, disambiguation, formats, country.
pub fn edition_label(e: &EditionDto) -> String {
    let formats: Vec<&str> = e.formats.iter().map(|f| f.as_str()).collect();
    let mut parts: Vec<String> = Vec::new();
    parts.extend(e.date.clone());
    parts.extend(e.disambiguation.clone());
    if !formats.is_empty() {
        parts.push(formats.join("+"));
    }
    parts.extend(e.country.clone());
    if parts.is_empty() {
        parts.push(e.title.clone());
    }
    parts.join(" · ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRow {
    pub id: TrackUid,
    pub recording: RecordingUid,
    pub disc: u32,
    pub number: String,
    pub title: String,
    pub credit: String,
    pub duration: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumPage {
    pub id: ReleaseGroupUid,
    pub title: String,
    pub credit: String,
    pub year: Option<i32>,
    pub editions: Vec<EditionRow>,
    /// The edition whose tracks are listed.
    pub shown: Option<ReleaseUid>,
    pub discs: u32,
    pub tracks: Vec<TrackRow>,
    /// The shown edition's facts ([`details::edition_facts`]).
    pub about: Vec<Fact>,
}

impl AlbumPage {
    pub fn track_ids(&self) -> Vec<TrackUid> {
        self.tracks.iter().map(|t| t.id).collect()
    }
}

/// An album, showing `edition` (else its default edition, else the first).
pub async fn album_page(
    mirror: &Mirror,
    id: ReleaseGroupUid,
    edition: Option<ReleaseUid>,
) -> Result<AlbumPage, ReadError> {
    let g = mirror.release_group(id).await?;
    let default = g.group.default_edition;
    let shown = edition.or(default).or_else(|| g.editions.first().map(|e| e.id));
    let editions = g
        .editions
        .iter()
        .map(|e| EditionRow { id: e.id, label: edition_label(e), is_default: Some(e.id) == default, hidden: e.hidden })
        .collect();
    let about = g.editions.iter().find(|e| Some(e.id) == shown).map(details::edition_facts).unwrap_or_default();
    let mut tracks = Vec::new();
    let mut discs = 0;
    if let Some(e) = shown {
        let page = match mirror.release(e).await {
            Ok(p) => Some(p),
            Err(ReadError::NotFound) => None,
            Err(other) => return Err(other),
        };
        for m in page.iter().flat_map(|p| &p.media) {
            discs += 1;
            // A song nothing plays is on the full page, which looks for a stream of it.
            tracks.extend(m.tracks.iter().filter(|t| t.playable).map(|t| TrackRow {
                id: t.id,
                recording: t.recording,
                disc: m.position,
                number: t.number.clone().unwrap_or_default(),
                title: t.title.clone(),
                credit: credit(&t.credit),
                duration: t.duration_ms.map(clock).unwrap_or_default(),
            }));
        }
    }
    Ok(AlbumPage {
        id,
        title: g.group.title,
        credit: credit(&g.group.credit),
        year: g.group.first_year,
        editions,
        shown,
        discs,
        tracks,
        about,
    })
}

/// One copy of a recording, as the format selector shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRow {
    /// "FLAC 24/96", "Opus 128 kbps".
    pub label: String,
    /// "local", "missing", … (only when it isn't simply present).
    pub status: Option<String>,
    /// How it came to be, or the provider it streams from: "rip verified", "ytmusic".
    pub origin: Option<String>,
    pub plays_by_default: bool,
    pub pinned: bool,
}

/// "FLAC 24/96", "Opus 128 kbps", "MP3".
pub fn copy_label(c: &CopyDto) -> String {
    let codec = c.codec.as_str().to_uppercase();
    match (c.lossless, c.bit_depth, c.sample_rate, c.bitrate_kbps) {
        (true, Some(bits), Some(rate), _) => format!("{codec} {bits}/{}", rate / 1000),
        (false, _, _, Some(kbps)) => format!("{codec} {kbps} kbps"),
        _ => codec,
    }
}

/// A service's name as people say it.
pub const fn service_name(s: Service) -> &'static str {
    match s {
        Service::Spotify => "Spotify",
        Service::YouTubeMusic => "YouTube Music",
        Service::YouTube => "YouTube",
        Service::SoundCloud => "SoundCloud",
        Service::Bandcamp => "Bandcamp",
        Service::Deezer => "Deezer",
        Service::Tidal => "Tidal",
        Service::Qobuz => "Qobuz",
        Service::ITunes => "iTunes",
    }
}

pub async fn copies(mirror: &Mirror, recording: RecordingUid) -> Result<Vec<CopyRow>, ReadError> {
    let list = mirror.recording_copies(recording).await?;
    Ok(list
        .copies
        .iter()
        .map(|c| CopyRow {
            label: copy_label(c),
            status: (c.status != CopyStatus::Present).then(|| c.status.as_str().replace('_', " ")),
            origin: c.provider.clone().or_else(|| match c.provenance {
                // Says nothing a listener can use.
                Provenance::Unknown => None,
                known => {
                    let provenance = known.as_str().replace('_', " ");
                    Some(match c.service {
                        Some(service) => format!("{provenance} from {}", service_name(service)),
                        None => provenance,
                    })
                }
            }),
            plays_by_default: c.plays_by_default,
            pinned: c.pinned,
        })
        .collect())
}

/// One playlist entry: matched to a track, or only what the file said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRow {
    /// The entry itself: what a remove or a move names.
    pub entry: PlaylistEntryUid,
    pub title: String,
    pub credit: String,
    pub duration: String,
    /// `None`: unmatched, or matched with nothing that plays.
    pub track: Option<TrackUid>,
    /// Matched to a library recording (by the import, the server's resolver or a person).
    pub matched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistPage {
    pub id: PlaylistUid,
    pub name: String,
    pub owner: String,
    pub entries: Vec<EntryRow>,
    pub unresolved: u32,
    /// The person may change the entries (owner or editor), else they only see them.
    pub editable: bool,
    /// The person owns it: only the owner shares it and hands it over.
    pub owned: bool,
    /// Who else it is shared with.
    pub members: Vec<MemberDto>,
}

impl PlaylistPage {
    /// What playing from entry `at` means: every playable entry, starting at the first
    /// playable one at or after `at`.
    pub fn play_from(&self, at: usize) -> Option<(Vec<TrackUid>, usize)> {
        let mut tracks = Vec::new();
        let mut start = None;
        for (i, e) in self.entries.iter().enumerate() {
            if let Some(t) = e.track {
                if i >= at && start.is_none() {
                    start = Some(tracks.len());
                }
                tracks.push(t);
            }
        }
        Some((tracks, start?))
    }

    /// Moving entry `at` one place down (or up): the entry it moves, the entry it then stands
    /// before (`None`: the end), and where it lands. `None` at the edge.
    pub fn one_place(&self, at: usize, down: bool) -> Option<(PlaylistEntryUid, Option<PlaylistEntryUid>, usize)> {
        let entry = self.entries.get(at)?.entry;
        let to = if down { at.checked_add(1).filter(|t| *t < self.entries.len())? } else { at.checked_sub(1)? };
        // Down: before the entry after the next one; up: before the one above.
        let before = if down { self.entries.get(at + 2).map(|e| e.entry) } else { Some(self.entries[to].entry) };
        Some((entry, before, to))
    }
}

/// "friend · may edit", "guest · may listen": someone a playlist is shared with.
pub fn member_line(m: &MemberDto) -> String {
    let may = match m.role {
        chorus_domain::playlist::Role::Editor => "may edit",
        chorus_domain::playlist::Role::Viewer => "may listen",
    };
    format!("{} · {may}", m.user)
}

/// What an edit did to the playlist itself: "renamed it to Night"; `None` for one of its entries.
pub fn playlist_edit_of_the_list(e: &PlaylistEditDto) -> Option<String> {
    let after = e.after.as_deref();
    match e.op {
        PlaylistEditOp::Renamed => Some(format!("renamed it to {}", after.unwrap_or("something else"))),
        PlaylistEditOp::Member => {
            let who = e.member.as_deref().unwrap_or("somebody");
            Some(match after {
                Some("editor") => format!("let {who} edit it"),
                Some(_) => format!("let {who} listen to it"),
                None => format!("took {who} off it"),
            })
        }
        _ => None,
    }
}

/// The songs an edit touched: "“Untrue”", "“Untrue” and 2 others", "3 songs" when no name is known.
pub fn playlist_edit_songs(e: &PlaylistEditDto) -> String {
    match (&e.song, e.entries) {
        (Some(title), 0 | 1) => format!("\u{201c}{title}\u{201d}"),
        (Some(title), 2) => format!("\u{201c}{title}\u{201d} and 1 other"),
        (Some(title), n) => format!("\u{201c}{title}\u{201d} and {} others", n - 1),
        (None, n) => crate::format::plural(usize::try_from(n).unwrap_or(usize::MAX), "song"),
    }
}

/// One line of a playlist's history: "2026-12-12 · owner removed 1 song · undone".
pub fn playlist_edit_line(e: &PlaylistEditDto) -> String {
    let verb = match e.op {
        PlaylistEditOp::Added => "added",
        PlaylistEditOp::Removed => "removed",
        PlaylistEditOp::Moved => "moved",
        PlaylistEditOp::Matched => "matched",
        PlaylistEditOp::Renamed | PlaylistEditOp::Member => "changed",
    };
    let who = e.by.as_deref().unwrap_or("a deleted account");
    let did = playlist_edit_of_the_list(e).unwrap_or_else(|| format!("{verb} {}", playlist_edit_songs(e)));
    let taking_back = if e.undoes.is_some() { " (taking an edit back)" } else { "" };
    let undone = if e.undone_by.is_some() { " · undone" } else { "" };
    format!("{} · {who} {did}{taking_back}{undone}", e.at.date())
}

pub fn entry_row(e: &EntryDto) -> EntryRow {
    match &e.track {
        Some(t) => EntryRow {
            entry: e.id,
            title: t.title.clone(),
            credit: t.artist.clone(),
            duration: t.duration_ms.map(clock).unwrap_or_default(),
            track: Some(t.id),
            matched: true,
        },
        None => EntryRow {
            entry: e.id,
            title: e
                .hints
                .title
                .clone()
                .or_else(|| e.hints.location.clone())
                .unwrap_or_else(|| "(unnamed entry)".to_owned()),
            credit: e.hints.artist.clone().unwrap_or_default(),
            duration: e.hints.duration_ms.map(clock).unwrap_or_default(),
            track: None,
            matched: e.recording.is_some(),
        },
    }
}

pub async fn playlist_page(mirror: &Mirror, id: PlaylistUid) -> Result<PlaylistPage, ReadError> {
    let d = mirror.playlist(id).await?;
    Ok(PlaylistPage {
        id,
        name: d.playlist.name,
        owner: d.playlist.owner,
        unresolved: d.playlist.unresolved,
        editable: d.playlist.kind.by_hand() && d.playlist.access != chorus_domain::playlist::Access::Viewer,
        owned: d.playlist.access == chorus_domain::playlist::Access::Owner,
        members: d.members,
        entries: d.entries.iter().map(entry_row).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(n: u128, title: &str, year: Option<i32>, p: Option<PrimaryType>, s: &[SecondaryType]) -> ReleaseGroupDto {
        ReleaseGroupDto {
            id: chorus_domain::id::Uid::from_u128(n),
            title: title.into(),
            credit: vec![],
            primary_type: p,
            secondary_types: s.to_vec(),
            first_year: year,
            editions: 1,
            default_edition: None,
            cover_url: None,
            hidden: false,
            owned: true,
            added_at: None,
        }
    }

    #[test]
    fn discography_groups_by_kind_newest_first() {
        let gs = [
            group(1, "Old", Some(1990), Some(PrimaryType::Album), &[]),
            group(2, "Single", Some(2001), Some(PrimaryType::Single), &[]),
            group(3, "Live at X", Some(2005), Some(PrimaryType::Album), &[SecondaryType::Live]),
            group(4, "New", Some(2020), Some(PrimaryType::Album), &[]),
            group(5, "Undated", None, None, &[]),
            group(6, "Best of", Some(2010), Some(PrimaryType::Album), &[SecondaryType::Compilation]),
        ];
        let s = discography(&gs);
        let kinds: Vec<Kind> = s.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, [Kind::Album, Kind::Single, Kind::Live, Kind::Compilation]);
        let albums: Vec<&str> = s[0].albums.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(albums, ["New", "Old", "Undated"]);
    }

    #[test]
    fn a_playlist_edit_reads_as_when_who_what() {
        let mut e = PlaylistEditDto {
            id: chorus_domain::id::Uid::from_u128(1),
            at: chorus_domain::time::UnixMs(0),
            by: Some("owner".into()),
            op: PlaylistEditOp::Removed,
            entries: 1,
            song: None,
            member: None,
            before: None,
            after: None,
            undoes: None,
            undone_by: Some(chorus_domain::id::Uid::from_u128(2)),
        };
        assert_eq!(playlist_edit_line(&e), "1970-01-01 · owner removed 1 song · undone");
        e.song = Some("Untrue".into());
        assert_eq!(playlist_edit_line(&e), "1970-01-01 · owner removed \u{201c}Untrue\u{201d} · undone");
        e.entries = 3;
        assert_eq!(playlist_edit_songs(&e), "\u{201c}Untrue\u{201d} and 2 others");
        e.song = None;
        (e.op, e.entries, e.by, e.undone_by, e.undoes) = (PlaylistEditOp::Added, 2, None, None, Some(e.id));
        assert_eq!(playlist_edit_line(&e), "1970-01-01 · a deleted account added 2 songs (taking an edit back)");
        (e.op, e.entries, e.undoes, e.after) = (PlaylistEditOp::Renamed, 0, None, Some("Night".into()));
        assert_eq!(playlist_edit_line(&e), "1970-01-01 · a deleted account renamed it to Night");
        (e.op, e.member, e.after) = (PlaylistEditOp::Member, Some("friend".into()), Some("editor".into()));
        assert_eq!(playlist_edit_of_the_list(&e).unwrap(), "let friend edit it");
        e.after = None;
        assert_eq!(playlist_edit_of_the_list(&e).unwrap(), "took friend off it");
    }

    #[test]
    fn playlists_play_from_the_next_playable_entry() {
        let row = |t: Option<u128>| EntryRow {
            matched: t.is_some(),
            entry: chorus_domain::id::Uid::from_u128(t.unwrap_or(99)),
            title: String::new(),
            credit: String::new(),
            duration: String::new(),
            track: t.map(chorus_domain::id::Uid::from_u128),
        };
        let page = PlaylistPage {
            id: chorus_domain::id::Uid::from_u128(1),
            name: "p".into(),
            owner: "o".into(),
            unresolved: 1,
            editable: true,
            owned: true,
            members: vec![],
            entries: vec![row(Some(10)), row(None), row(Some(11)), row(Some(12))],
        };
        let (tracks, start) = page.play_from(1).unwrap();
        assert_eq!((tracks.len(), start), (3, 1), "the unmatched entry is skipped; play starts at 11");
        assert_eq!(page.play_from(0).unwrap().1, 0);
        assert_eq!(page.play_from(4), None);

        let id = chorus_domain::id::Uid::from_u128;
        assert_eq!(page.one_place(0, true), Some((id(10), Some(id(11)), 1)), "down: before the one after next");
        assert_eq!(page.one_place(2, true), Some((id(11), None, 3)), "down to the end");
        assert_eq!(page.one_place(3, true), None, "the last can't go down");
        assert_eq!(page.one_place(2, false), Some((id(11), Some(id(99)), 1)), "up: before the one above");
        assert_eq!(page.one_place(0, false), None, "the first can't go up");
    }
}
