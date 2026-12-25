//! Which of a source's recordings is one of ours (`Purpose::LinkSource`): an equal ISRC, else the
//! library's own merge rule (`identity::best_match`: same artists, title and version within 2 s,
//! and with two different ISRCs only beside a remaster word; owner, session 006).
//!
//! Artists agree through the alias book: a source that credits a band's members besides the band
//! names the same artists when MusicBrainz says they are members (owner, session 016).

use chorus_domain::guests::Guests;

use super::album_title::album_title;
use super::{ArtistAgreement, Evidence, HeardOn, LengthFit, LengthProfile, RecordingFacts, Verdict, best_match};
use crate::aliases::AliasBook;
use crate::lookup::Record;
use crate::model::Facts;
use crate::normal::{NameKey, Title, mentions_remaster};

/// The best of `records` (the source's order: the most popular first) for our song. Of several that fit, the one on
/// our album: the same recording is also on compilations, which may be the better known.
pub fn best_recording(ours: &Facts, records: &[Record], book: &AliasBook) -> Option<(usize, Verdict, Vec<Evidence>)> {
    by_isrc(ours, records).or_else(|| {
        let on_ours = |r: &Record| album(&r.facts).is_some() && album(&r.facts) == album(ours);
        let mut order: Vec<usize> = (0..records.len()).collect();
        order.sort_by_cached_key(|i| !on_ours(&records[*i]));
        let theirs = |i: &usize| facts(&records[*i].facts, agreed_artists(ours, &records[*i].facts, book));
        let candidates: Vec<RecordingFacts<NameKey>> = order.iter().map(theirs).collect();
        let (i, verdict, evidence) = best_match(&facts(ours, keys(&ours.artists)), &candidates)?;
        Some((order[i], verdict, evidence))
    })
}

fn album(f: &Facts) -> Option<NameKey> {
    f.release_title.as_deref().map(|t| album_title(t).core_key())
}

/// A shared ISRC, unless the lengths say it was registered twice. The copy on our album first: the
/// same recording is also on compilations.
fn by_isrc(ours: &Facts, records: &[Record]) -> Option<(usize, Verdict, Vec<Evidence>)> {
    let shared = |f: &Facts| ours.isrcs.iter().find(|i| f.isrcs.contains(i)).cloned();
    let plausible = |f: &Facts| match (ours.length, f.length) {
        (Some(a), Some(b)) => LengthProfile::Listen.fit(a, b) != LengthFit::Far,
        _ => true,
    };
    let mut hits = records.iter().enumerate().filter(|(_, r)| shared(&r.facts).is_some() && plausible(&r.facts));
    let first = hits.next()?;
    let best = std::iter::once(first).chain(hits).find(|(_, r)| album(&r.facts) == album(ours)).unwrap_or(first);
    let evidence = shared(&best.1.facts).map(|value| Evidence::Isrc { value });
    Some((best.0, Verdict::Merge { confidence: 1.0 }, evidence.into_iter().collect()))
}

fn keys(names: &[String]) -> Vec<NameKey> {
    let mut keys: Vec<NameKey> = names.iter().map(|n| NameKey::artist(n)).collect();
    keys.sort();
    keys.dedup();
    keys
}

/// Their artists' keys, or ours when the book says they are the same people.
fn agreed_artists(ours: &Facts, theirs: &Facts, book: &AliasBook) -> Vec<NameKey> {
    match book.agreement(&ours.artists, &theirs.artists) {
        ArtistAgreement::Same | ArtistAgreement::Alias | ArtistAgreement::BandMembers => keys(&ours.artists),
        ArtistAgreement::Subset | ArtistAgreement::None => keys(&theirs.artists),
    }
}

fn facts(f: &Facts, artists: Vec<NameKey>) -> RecordingFacts<NameKey> {
    let title = f.title.as_deref().unwrap_or_default();
    RecordingFacts {
        linked: Vec::new(),
        // Another source's ids: never the MusicBrainz ones this rule compares.
        mbids: Vec::new(),
        isrcs: f.isrcs.clone(),
        artists,
        lead: None,
        guests: Guests::default(),
        title: Title::parse(title),
        less_album: None,
        duration_ms: f.length.map(|l| l.ms),
        releases: Vec::new(),
        heard_on: HeardOn::Unknown,
        albums: Vec::new(),
        remastered: mentions_remaster(title) || f.release_title.as_deref().is_some_and(mentions_remaster),
    }
}
