//! What the server knows about a song, an edition, an artist and each copy, as label/value
//! facts every client shows the same way (owner, session 014: "basically the interesting
//! metadata of the server is all hidden"). Pure functions over the wire DTOs, plus the
//! **song page** read from the mirror (works offline). TUI.md §Details.

use std::fmt::Write as _;

use chorus_domain::asset::{CopyKind, CopyMedia, CopyStatus, Provenance};
use chorus_domain::catalog::{CreditRole, FactSource};
use chorus_domain::id::{ArtistUid, CopyUid, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_domain::stream::ProviderId;
use chorus_domain::time::UnixMs;
use chorus_domain::title::RecordingVersion;
use chorus_wire::catalog::{ArtistProfile, CopyDto, EditionDto, OtherVersion, RecordingPage, RoleDto};

use crate::client::Client;
use crate::explore::{copy_label, service_name};
use crate::format::{clock, credit};
use crate::reads::{ReadError, Reads};

/// One line of facts: "ISRC  GBAYE0601498".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub label: String,
    pub value: String,
    /// The page that tells more, at the service that says it.
    pub link: Option<String>,
}

fn fact(label: impl Into<String>, value: impl Into<String>) -> Fact {
    Fact { label: label.into(), value: value.into(), link: None }
}

/// The id at MusicBrainz, and its page there; `kind`: "recording", "release", "artist".
fn push_musicbrainz(out: &mut Vec<Fact>, kind: &str, id: Option<&String>) {
    if let Some(id) = id.filter(|id| !id.is_empty()) {
        let link = Some(format!("https://musicbrainz.org/{kind}/{id}"));
        out.push(Fact { link, ..fact("MusicBrainz", id.clone()) });
    }
}

/// Wire names read as words: `rip_verified` → "rip verified".
fn words(s: &str) -> String {
    s.replace('_', " ")
}

/// Where a fact came from, as people say it.
pub const fn source_name(s: FactSource) -> &'static str {
    match s {
        FactSource::User => "you",
        FactSource::MusicBrainz => "MusicBrainz",
        FactSource::FileTag => "the file's tags",
        FactSource::Provider => "a streaming provider",
    }
}

/// A pushed fact only when there is a value.
fn push(out: &mut Vec<Fact>, label: &str, value: Option<String>) {
    if let Some(v) = value.filter(|v| !v.is_empty()) {
        out.push(fact(label, v));
    }
}

/// A recording's own facts (credits, copies and appearances are listed apart).
pub fn recording_facts(r: &RecordingPage) -> Vec<Fact> {
    let mut out = Vec::new();
    push(&mut out, "Length", r.duration_ms.map(clock));
    push(&mut out, "Version", r.version.and_then(version_said));
    push(&mut out, "ISRC", r.isrc.clone());
    push_musicbrainz(&mut out, "recording", r.mbid.as_ref());
    if !r.owned {
        out.push(fact("In the library", "no file of it is here"));
    }
    if r.hidden {
        out.push(fact("Hidden", "yes (shown because hidden songs are on)"));
    }
    out
}

/// "performer · Colin Greenwood (as C. Greenwood) · bass guitar · from MusicBrainz".
pub fn role_fact(r: &RoleDto) -> Fact {
    let mut value = r.name.clone();
    if let Some(a) = r.credited_as.as_ref().filter(|a| **a != r.name) {
        value = format!("{value} (as {a})");
    }
    if !r.what.is_empty() {
        value = format!("{value} · {}", r.what.join(", "));
    }
    fact(words(r.role.as_str()), format!("{value} · from {}", source_name(r.source)))
}

/// An edition's facts: what tells it apart and where it comes from.
pub fn edition_facts(e: &EditionDto) -> Vec<Fact> {
    let mut out = Vec::new();
    push(&mut out, "Released", e.date.clone());
    push(&mut out, "Status", e.status.map(|s| words(s.as_str())));
    push(&mut out, "Country", e.country.clone());
    let formats: Vec<&str> = e.formats.iter().map(|f| f.as_str()).collect();
    let media = if e.media == 1 { "1 medium".to_owned() } else { format!("{} media", e.media) };
    out.push(fact("Media", if formats.is_empty() { media } else { format!("{media} · {}", formats.join(" + ")) }));
    push(&mut out, "Packaging", e.packaging.clone());
    push(&mut out, "Barcode", e.barcode.clone());
    push(&mut out, "Note", e.disambiguation.clone());
    let lossless = if e.rank.owned_lossless { " · lossless owned" } else { "" };
    out.push(fact(
        "In the library",
        format!("{} of {} tracks have a copy{lossless}", e.rank.present_copies, e.rank.tracks),
    ));
    push_musicbrainz(&mut out, "release", e.mbid.as_ref());
    if e.hidden {
        out.push(fact("Hidden", "yes"));
    }
    out
}

/// An artist's facts: kind, names, ids, every relation with its dates and source.
pub fn artist_facts(p: &ArtistProfile) -> Vec<Fact> {
    let mut out = Vec::new();
    push(&mut out, "Kind", p.kind.map(|k| words(k.as_str())));
    push(&mut out, "Sort name", p.sort_name.clone().filter(|s| *s != p.name));
    push(&mut out, "Note", p.disambiguation.clone());
    let aliases: Vec<String> = p
        .aliases
        .iter()
        .filter(|a| a.text != p.name)
        .map(|a| format!("{} ({}, {})", a.text, words(a.kind.as_str()), words(a.source.as_str())))
        .collect();
    push(&mut out, "Also known as", Some(aliases.join(" · ")));
    push_musicbrainz(&mut out, "artist", p.mbid.as_ref());
    for r in &p.relations {
        let kind = words(r.kind.as_str());
        let label = if r.outgoing { kind } else { format!("{kind} (of this artist)") };
        let span = match (&r.begin, &r.end) {
            (Some(b), Some(e)) => format!(" · {b}–{e}"),
            (Some(b), None) => format!(" · since {b}"),
            (None, Some(e)) => format!(" · until {e}"),
            (None, None) => String::new(),
        };
        out.push(fact(label, format!("{}{span} · from {}", r.name, source_name(r.source))));
    }
    out
}

const fn kind_said(kind: CopyKind) -> &'static str {
    match kind {
        CopyKind::Local => "a file in the library",
        CopyKind::Cached => "a stream, kept since it played",
        CopyKind::Remote => "a stream",
        CopyKind::Cd => "a disc in the drive",
    }
}

/// How a copy got here; `None` when nobody knows, or when its kind says it already.
fn came_from(c: &CopyDto) -> Option<String> {
    let how = match c.provenance {
        Provenance::Rip => "a CD",
        Provenance::RipVerified => "a CD, checked to be exact",
        Provenance::Transcode => "another copy, converted",
        Provenance::Download => "a download",
        Provenance::Purchase => "a purchase",
        Provenance::Upload => "an upload",
        Provenance::Capture => "a recording of a stream",
        Provenance::StreamCache | Provenance::Stream | Provenance::Unknown => {
            return c.service.map(|s| service_name(s).to_owned());
        }
    };
    Some(match c.service {
        Some(s) => format!("{how} from {}", service_name(s)),
        None => how.to_owned(),
    })
}

/// One copy, everything about it: the format, where it is, how it came to be.
pub fn copy_facts(c: &CopyDto) -> Vec<Fact> {
    let mut out = Vec::new();
    // A stream's codec is its service's usual one until it first plays: no fact yet.
    let mut format = if c.codec_known { vec![c.codec.as_str().replace('_', " ").to_uppercase()] } else { Vec::new() };
    format.extend(c.bit_depth.map(|b| format!("{b}-bit")));
    format.extend(c.sample_rate.map(|r| format!("{:.1} kHz", f64::from(r) / 1000.0)));
    format.extend(c.bitrate_kbps.map(|k| format!("{k} kbps")));
    format.extend(c.channels.map(|n| match n {
        1 => "mono".to_owned(),
        2 => "stereo".to_owned(),
        n => format!("{n} channels"),
    }));
    if c.lossless {
        format.push("lossless".to_owned());
    }
    if format.is_empty() {
        format.push("known once it has played".to_owned());
    }
    out.push(fact("Format", format.join(" · ")));
    push(&mut out, "Length", c.duration_ms.map(clock));
    let video = if c.media == CopyMedia::Video { ", a video" } else { "" };
    out.push(fact("Kind", format!("{}{video}", kind_said(c.kind))));
    push(&mut out, "Came from", came_from(c));
    if c.status != CopyStatus::Present {
        out.push(fact("Status", words(c.status.as_str())));
    }
    push(&mut out, "File", c.path.clone());
    if let Some(p) = c.provider.as_deref() {
        let name = ProviderId::parse(p).map_or(p, |known| known.display_name());
        out.push(Fact { link: c.web_url.clone(), ..fact("Provider", name) });
    }
    if let (Some(s), Some(e)) = (c.segment_start_ms, c.segment_end_ms) {
        out.push(fact("Segment", format!("{}–{} of the file", clock(s), clock(e))));
    }
    out.push(fact("Added", UnixMs(c.added_at).date()));
    let mut plays = Vec::new();
    if c.pinned {
        plays.push("this one, you chose it".to_owned());
    } else if c.plays_by_default {
        plays.push("this one".to_owned());
    }
    if !c.pinned_on.is_empty() {
        plays.push(format!(
            "chosen for {} edition{}",
            c.pinned_on.len(),
            if c.pinned_on.len() == 1 { "" } else { "s" }
        ));
    }
    push(&mut out, "Plays", Some(plays.join(" · ")));
    out
}

/// One edition a song is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appearance {
    pub group: ReleaseGroupUid,
    pub edition: ReleaseUid,
    /// "OK Computer · disc 1 · track 6".
    pub label: String,
}

/// One copy on the song page: its one-line label and every fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyDetail {
    pub id: CopyUid,
    /// The track it was found on (what "play this copy" queues) [G-213].
    pub track: Option<chorus_domain::id::TrackUid>,
    /// The user chose this copy on every edition.
    pub pinned: bool,
    /// The edition whose tags named this copy (where "pin on its edition" pins it) [G-212].
    pub edition: Option<ReleaseUid>,
    /// The user chose this copy on that edition.
    pub pinned_on_edition: bool,
    pub label: String,
    pub facts: Vec<Fact>,
}

/// Everything about one song (a recording): facts, credits, copies, where it appears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongPage {
    pub id: RecordingUid,
    pub title: String,
    pub credit: String,
    pub facts: Vec<Fact>,
    pub credits: Vec<Fact>,
    /// Who each of `credits` is, and as what, in the same order.
    pub people: Vec<(ArtistUid, CreditRole)>,
    pub copies: Vec<CopyDetail>,
    /// Where anybody can hear it ([`public_page`]).
    pub link: Option<String>,
    pub appearances: Vec<Appearance>,
    /// "live", "re recording"; `None`: the song itself, or nothing is known.
    pub version: Option<String>,
    /// The song it is a version of and its other versions here.
    pub versions: Vec<OtherVersion>,
    /// What it was made from and what was made from it, each kind under its name ("Samples", "Remixes").
    pub related: Vec<(&'static str, Vec<OtherVersion>)>,
}

/// The public page of the stream that plays by default, else of the first one that is still there.
fn public_page(copies: &[CopyDto]) -> Option<String> {
    let there = || copies.iter().filter(|c| c.status == CopyStatus::Present && c.web_url.is_some());
    there().find(|c| c.plays_by_default).or_else(|| there().next())?.web_url.clone()
}

/// Build a song page from what the server sent (pure: the read is [`song_page`]).
pub fn song(r: &RecordingPage, copies: &[CopyDto]) -> SongPage {
    SongPage {
        id: r.id,
        title: r.title.clone(),
        credit: credit(&r.credit),
        facts: recording_facts(r),
        credits: r.roles.iter().map(role_fact).collect(),
        people: r.roles.iter().map(|w| (w.artist, w.role)).collect(),
        copies: copies
            .iter()
            .map(|c| CopyDetail {
                id: c.id,
                track: c.found_on_track,
                pinned: c.pinned,
                edition: c.found_on_edition,
                pinned_on_edition: c.found_on_edition.is_some_and(|e| c.pinned_on.contains(&e)),
                label: copy_label(c),
                facts: copy_facts(c),
            })
            .collect(),
        link: public_page(copies),
        appearances: r
            .appearances
            .iter()
            .map(|a| {
                let mut label = a.edition_title.clone();
                if a.disc > 1 {
                    let _ = write!(label, " · disc {}", a.disc); // writing to a String cannot fail
                }
                if let Some(n) = a.number.clone().or_else(|| a.position.map(|p| p.to_string())) {
                    let _ = write!(label, " · track {n}");
                }
                if a.title != r.title {
                    let _ = write!(label, " · as \"{}\"", a.title);
                }
                Appearance { group: a.group, edition: a.edition, label }
            })
            .collect(),
        version: r.version.and_then(version_said),
        versions: r.versions.clone(),
        related: related(r),
    }
}

/// Medleys first, then what the server sends: each kind of it together.
fn related(r: &RecordingPage) -> Vec<(&'static str, Vec<OtherVersion>)> {
    let kinds = r.related.chunk_by(|a, b| (a.tie, a.outgoing) == (b.tie, b.outgoing));
    [("Songs in it", &r.medley_songs), ("Medleys with it", &r.medleys)]
        .into_iter()
        .filter(|(_, songs)| !songs.is_empty())
        .map(|(name, songs)| (name, songs.clone()))
        .chain(kinds.map(|k| (k[0].tie.said(k[0].outgoing), k.iter().map(|x| x.song.clone()).collect())))
        .collect()
}

/// What kind of version it is, where that tells a person something.
fn version_said(v: RecordingVersion) -> Option<String> {
    match v {
        RecordingVersion::Original | RecordingVersion::Unknown | RecordingVersion::Other => None,
        said => Some(words(said.as_str())),
    }
}

/// A song's page. The mirror holds one's own library: a song that only plays from elsewhere (a radio's, a mix's) is
/// asked of the server.
pub async fn any_song_page(client: &Client, id: RecordingUid) -> Result<SongPage, ReadError> {
    match song_page(client.reads(), id).await {
        Err(ReadError::NotFound) => song_page(client.api(), id).await,
        page => page,
    }
}

async fn song_page<R: Reads + Sync>(reads: &R, id: RecordingUid) -> Result<SongPage, ReadError> {
    let r = reads.recording(id).await?;
    let copies = match reads.recording_copies(id).await {
        Ok(list) => list.copies,
        Err(ReadError::NotFound) => Vec::new(),
        Err(other) => return Err(other),
    };
    Ok(song(&r, &copies))
}

/// Choose which copy of a song plays on `edition`, or (`None`) on every edition; `copy: None`
/// goes back to the automatic pick there [G-212]. Answers its page with the copies as the
/// server now has them (the mirror follows with the next sync).
pub async fn pin_copy(
    client: &Client,
    song_id: RecordingUid,
    edition: Option<ReleaseUid>,
    copy: Option<CopyUid>,
) -> Result<SongPage, ReadError> {
    let list = client.api().set_copy_pin(song_id, edition, copy).await?;
    let r = client.reads().recording(song_id).await?;
    Ok(song(&r, &list.copies))
}

#[cfg(test)]
mod tests {
    use chorus_domain::asset::Service;
    use chorus_domain::audio::Codec;
    use chorus_domain::catalog::SongTie;
    use chorus_domain::id::Uid;
    use chorus_wire::catalog::{AppearanceDto, RelatedSong};

    use super::*;

    fn copy() -> CopyDto {
        CopyDto {
            id: Uid::from_u128(9),
            kind: CopyKind::Local,
            media: CopyMedia::Audio,
            codec: Codec::Flac,
            codec_known: true,
            explicit: false,
            lossless: true,
            bitrate_kbps: Some(1011),
            sample_rate: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            duration_ms: Some(83_000),
            provenance: Provenance::RipVerified,
            service: None,
            status: CopyStatus::Present,
            segment_start_ms: None,
            segment_end_ms: None,
            path: Some("Artist/Album/01 Song.flac".into()),
            provider: None,
            web_url: None,
            found_on_track: None,
            found_on_edition: None,
            added_at: 951_782_400_000,
            plays_by_default: true,
            pinned: false,
            pinned_on: vec![],
            stream_url: None,
        }
    }

    fn value<'a>(facts: &'a [Fact], label: &str) -> Option<&'a str> {
        facts.iter().find(|f| f.label == label).map(|f| f.value.as_str())
    }

    #[test]
    fn a_copy_says_its_format_file_origin_and_date() {
        let f = copy_facts(&copy());
        assert_eq!(value(&f, "Format"), Some("FLAC · 16-bit · 44.1 kHz · 1011 kbps · stereo · lossless"));
        assert_eq!(value(&f, "Came from"), Some("a CD, checked to be exact"));
        assert_eq!(value(&f, "File"), Some("Artist/Album/01 Song.flac"));
        assert_eq!(value(&f, "Added"), Some("2000-02-29"));
        assert_eq!(value(&f, "Plays"), Some("this one"));
        assert_eq!(value(&f, "Status"), None, "a present copy says nothing about its status");
        assert_eq!(value(&f, "Provider"), None, "empty facts are left out");
    }

    #[test]
    fn a_stream_and_a_song_lead_to_their_pages_elsewhere() {
        let at = "https://a.bandcamp.com/track/b";
        let c = CopyDto { provider: Some("bandcamp".into()), web_url: Some(at.into()), ..copy() };
        let facts = copy_facts(&c);
        let provider = facts.iter().find(|f| f.label == "Provider").unwrap();
        assert_eq!((provider.value.as_str(), provider.link.as_deref()), ("Bandcamp", Some(at)));
        assert!(facts.iter().filter(|f| f.label != "Provider").all(|f| f.link.is_none()));

        let mut out = Vec::new();
        push_musicbrainz(&mut out, "recording", None);
        push_musicbrainz(&mut out, "recording", Some(&"r1".to_owned()));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].link.as_deref(), Some("https://musicbrainz.org/recording/r1"));
    }

    #[test]
    fn a_song_is_shared_by_the_stream_that_plays() {
        let stream = |at: &str, status, plays_by_default| CopyDto {
            kind: CopyKind::Remote,
            web_url: Some(at.into()),
            status,
            plays_by_default,
            ..copy()
        };
        let (gone, good) = (stream("gone", CopyStatus::Missing, false), stream("good", CopyStatus::Present, false));
        let plays = stream("plays", CopyStatus::Present, true);
        let link = |copies: &[CopyDto]| public_page(copies);
        assert_eq!(link(&[gone.clone(), good.clone(), plays]).as_deref(), Some("plays"));
        assert_eq!(link(&[copy(), gone.clone(), good]).as_deref(), Some("good"), "a file plays");
        assert_eq!(link(&[copy(), gone]), None);
    }

    #[test]
    fn a_stream_not_played_yet_states_no_format() {
        let c = CopyDto {
            kind: CopyKind::Remote,
            provenance: Provenance::Stream,
            codec: Codec::Opus,
            codec_known: false,
            lossless: false,
            bitrate_kbps: None,
            sample_rate: None,
            bit_depth: None,
            channels: None,
            ..copy()
        };
        assert_eq!(value(&copy_facts(&c), "Format"), Some("known once it has played"));
        assert_eq!(value(&copy_facts(&c), "Came from"), None, "its kind says it");
    }

    #[test]
    fn a_download_names_the_service_it_came_from() {
        let mut c = copy();
        c.provenance = Provenance::Download;
        c.service = Some(Service::YouTubeMusic);
        assert_eq!(value(&copy_facts(&c), "Came from"), Some("a download from YouTube Music"));
        c.provenance = Provenance::Unknown;
        c.service = None;
        assert_eq!(value(&copy_facts(&c), "Came from"), None, "nobody knows");
    }

    #[test]
    fn a_song_lists_credits_with_their_source_and_where_it_appears() {
        let r = RecordingPage {
            id: Uid::from_u128(1),
            title: "Song".into(),
            credit: vec![],
            duration_ms: Some(83_000),
            isrc: Some("GBAAA0000001".into()),
            mbid: None,
            version: None,
            appearances: vec![AppearanceDto {
                track: Uid::from_u128(2),
                edition: Uid::from_u128(3),
                edition_title: "Album".into(),
                group: Uid::from_u128(4),
                disc: 2,
                position: Some(6),
                number: None,
                title: "Song (remaster)".into(),
            }],
            roles: vec![RoleDto {
                artist: Uid::from_u128(5),
                name: "Someone".into(),
                role: CreditRole::Producer,
                credited_as: Some("S.".into()),
                what: vec!["additional".into()],
                source: FactSource::MusicBrainz,
            }],
            versions: vec![],
            related: vec![
                made(SongTie::RemixOf, true, 6),
                made(SongTie::Samples, false, 7),
                made(SongTie::Samples, false, 8),
            ],
            medley_songs: vec![],
            medleys: vec![made(SongTie::Samples, false, 9).song],
            hidden: false,
            owned: true,
        };
        let p = song(&r, &[copy()]);
        assert_eq!(value(&p.facts, "ISRC"), Some("GBAAA0000001"));
        assert_eq!(value(&p.facts, "Length"), Some("1:23"));
        assert_eq!(p.credits, [fact("producer", "Someone (as S.) · additional · from MusicBrainz")]);
        assert_eq!(p.people, [(Uid::from_u128(5), CreditRole::Producer)]);
        assert_eq!(p.appearances[0].label, "Album · disc 2 · track 6 · as \"Song (remaster)\"");
        assert_eq!(p.copies[0].label, "FLAC 16/44");
        let kinds: Vec<_> = p.related.iter().map(|(name, songs)| (*name, songs.len())).collect();
        assert_eq!(kinds, [("Medleys with it", 1), ("Remix of", 1), ("Sampled by", 2)]);
    }

    fn made(tie: SongTie, outgoing: bool, id: u128) -> RelatedSong {
        let song = OtherVersion {
            id: Uid::from_u128(id),
            title: "Another".into(),
            version: None,
            duration_ms: None,
            owned: true,
            is_song: false,
            track: None,
            album: None,
        };
        RelatedSong { tie, outgoing, song }
    }
}
