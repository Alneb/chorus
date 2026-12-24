//! What MusicBrainz's relations say, in the words the store keeps them by: artists of artists, recordings of
//! recordings, the works a recording performs, and who played, produced and wrote it.

use chorus_domain::catalog::CreditRole;
use chorus_metadata::relations::{ArtistTie, Credited, Performance, RecordingTie, Relations};

use super::document::{Recording, Relation};

/// The kinds of an artist's relations we keep: MusicBrainz's word, ours, and whether ours reads the same way (theirs
/// goes from the person to the stage name, and from the member to the collaboration; ours the other way).
const ARTIST_TIES: [(&str, &str, bool); 8] = [
    ("member of band", "member_of", true),
    ("subgroup", "subgroup_of", true),
    ("artist rename", "renamed_to", true),
    ("founder", "founder_of", true),
    ("supporting musician", "supporting_musician_of", true),
    ("tribute", "tribute_to", true),
    ("collaboration", "collaboration", false),
    ("is person", "is_person", false),
];
/// The same of a recording's: MusicBrainz says an original "has a karaoke version".
const RECORDING_TIES: [(&str, &str, bool); 8] = [
    ("edit", "edit_of", true),
    ("remix", "remix_of", true),
    ("samples material", "samples", true),
    ("DJ-mix", "dj_mix_of", true),
    ("mashes up", "mashup_of", true),
    ("instrumental", "instrumental_of", false),
    ("a cappella", "a_cappella_of", false),
    ("karaoke", "karaoke_of", false),
];
/// The work types the store has a name for, beside the ones it files as "other".
const WORK_KINDS: [&str; 24] = [
    "song",
    "aria",
    "ballet",
    "cantata",
    "concerto",
    "etude",
    "incidental_music",
    "madrigal",
    "mass",
    "motet",
    "musical",
    "opera",
    "operetta",
    "oratorio",
    "overture",
    "partita",
    "quartet",
    "sonata",
    "song_cycle",
    "soundtrack",
    "suite",
    "symphonic_poem",
    "symphony",
    "zarzuela",
];

/// Our kind of this relation, and whether it reads from the record to the other.
fn tie(kinds: &[(&'static str, &'static str, bool)], r: &Relation) -> Option<(&'static str, bool)> {
    let (_, ours, same_way) = kinds.iter().find(|(theirs, ..)| *theirs == r.kind)?;
    Some((*ours, (r.direction.as_deref() != Some("backward")) == *same_way))
}

/// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`; a date with gaps says too little.
fn partial_date(s: Option<String>) -> Option<String> {
    s.filter(|d| {
        matches!(d.len(), 4 | 7 | 10)
            && d.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
    })
}

fn work_kind(theirs: &str) -> String {
    let ours = theirs.to_lowercase().replace([' ', '-'], "_").replace('é', "e");
    if WORK_KINDS.contains(&ours.as_str()) { ours } else { "other".to_owned() }
}

pub(super) fn artist_ties(relations: Vec<Relation>) -> Vec<ArtistTie> {
    let one = |r: Relation| {
        let (kind, outgoing) = tie(&ARTIST_TIES, &r)?;
        let (begin, end) = (partial_date(r.begin), partial_date(r.end));
        Some(ArtistTie { other: r.artist?.id, kind, outgoing, begin, end, attributes: r.attributes })
    };
    relations.into_iter().filter_map(one).collect()
}

/// What an artist did on a recording or a work: MusicBrainz's word, our role, and what the role leaves out. Others are no
/// credit of the music (a video's director, whom it samples).
const ROLES: [(&str, CreditRole, &str); 27] = [
    ("composer", CreditRole::Composer, ""),
    ("lyricist", CreditRole::Lyricist, ""),
    ("writer", CreditRole::Writer, ""),
    ("librettist", CreditRole::Librettist, ""),
    ("arranger", CreditRole::Arranger, ""),
    ("instrument arranger", CreditRole::Arranger, ""),
    ("vocal arranger", CreditRole::Arranger, ""),
    ("orchestrator", CreditRole::Orchestrator, ""),
    ("producer", CreditRole::Producer, ""),
    ("engineer", CreditRole::Engineer, ""),
    ("recording", CreditRole::Engineer, "recording"),
    ("sound", CreditRole::Engineer, "sound"),
    ("audio", CreditRole::Engineer, "audio"),
    ("balance", CreditRole::Engineer, "balance"),
    ("editor", CreditRole::Engineer, "editing"),
    ("programming", CreditRole::Engineer, "programming"),
    ("mix", CreditRole::Mixer, ""),
    ("mastering", CreditRole::Mastering, ""),
    ("remixer", CreditRole::Remixer, ""),
    ("conductor", CreditRole::Conductor, ""),
    ("performer", CreditRole::Performer, ""),
    ("instrument", CreditRole::Performer, ""),
    ("vocal", CreditRole::Performer, "vocals"),
    ("concertmaster", CreditRole::Performer, "concertmaster"),
    ("performing orchestra", CreditRole::Orchestra, ""),
    ("mix-DJ", CreditRole::DjMixer, ""),
    ("compiler", CreditRole::Compiler, ""),
];

/// Who took part, by one relation of the recording or of a work it performs.
fn credited(recording: &str, r: &Relation) -> Option<Credited> {
    let artist = r.artist.as_ref()?;
    let (_, role, word) = ROLES.iter().find(|(theirs, ..)| *theirs == r.kind)?;
    // "task" only announces a text that isn't among the attributes.
    let mut what: Vec<String> = r.attributes.iter().filter(|a| *a != "task").cloned().collect();
    // "lead vocals" says "vocals" already.
    if !word.is_empty() && !what.iter().any(|w| w.contains(word)) {
        what.push((*word).to_owned());
    }
    let credited_as = r.credited_as.as_deref().map(str::trim).filter(|n| !n.is_empty() && *n != artist.name);
    Some(Credited {
        recording: recording.to_owned(),
        artist: artist.id.clone(),
        name: artist.name.clone(),
        credited_as: credited_as.map(str::to_owned),
        role: *role,
        what,
    })
}

/// What a recording's relations say, into `out`.
pub(super) fn recording_ties(recording: Recording, out: &mut Relations) {
    let id = recording.id;
    for r in recording.relations {
        out.credits.extend(credited(&id, &r));
        if let Some(other) = &r.recording
            && let Some((kind, outgoing)) = tie(&RECORDING_TIES, &r)
        {
            let (from, to) = if outgoing { (id.clone(), other.id.clone()) } else { (other.id.clone(), id.clone()) };
            out.ties.push(RecordingTie { from, to, kind });
        } else if r.kind == "performance"
            && let Some(work) = r.work
        {
            out.credits.extend(work.relations.iter().filter_map(|w| credited(&id, w)));
            let marked = |mark: &str| r.attributes.iter().any(|a| a == mark);
            let kind = if marked("medley") {
                "medley"
            } else if marked("partial") {
                "partial"
            } else {
                "performance"
            };
            out.performances.push(Performance {
                recording: id.clone(),
                work: work.id,
                title: work.title,
                work_kind: work.kind.as_deref().map(work_kind),
                kind,
                live: marked("live"),
                cover: marked("cover"),
                instrumental: marked("instrumental"),
            });
        }
    }
    out.recordings.push(id);
}
