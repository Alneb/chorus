//! Which of the records a source found is our song ([`super::songs`]).

use std::cmp::Reverse;
use std::collections::BTreeSet;

use chorus_domain::identity::{REVIEW_LENGTH_MS, SAME_LENGTH_MS};
use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::{Record, Related};
use chorus_metadata::model::Facts;
use chorus_metadata::rules::album_title::album_title;
use chorus_metadata::rules::recording::best_recording;
use chorus_metadata::rules::{Evidence, RULE_SET, Verdict};
use chorus_store::{Actor, Decision};
use serde_json::json;

/// Why a record is ours that isn't the only one to fit, or doesn't fit to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Weak {
    /// Several fit, all by the same artists.
    Doubles,
    /// By exactly our artists' ids, but up to 5 s longer or shorter, or of a length nobody wrote there.
    Near,
}

impl Weak {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Doubles => "doubles",
            Self::Near => "near",
        }
    }

    /// The most to trust it.
    const fn at_most(self) -> f64 {
        match self {
            Self::Doubles => 0.85,
            Self::Near => 0.8,
        }
    }
}

/// The one record that is our song.
pub(super) struct Found {
    pub(super) record: Record,
    pub(super) confidence: f64,
    pub(super) evidence: Vec<Evidence>,
    /// The id a match told that chose it from others that fit as well, or that found it.
    pub(super) by: Option<String>,
    pub(super) weak: Option<Weak>,
    /// The alias book with the names learned on the way.
    pub(super) names: Option<AliasBook>,
}

impl Found {
    /// Whether it was found by an ISRC, not by a match's word.
    pub(super) fn by_isrc(&self) -> bool {
        self.by.is_none() && self.evidence.iter().any(|e| matches!(e, Evidence::Isrc { .. }))
    }

    /// The reason to link it, for the journal.
    pub(super) fn why(&self) -> Decision {
        let told = self.by.as_ref().map(|id| json!({ "told": id }));
        Decision {
            actor: Actor::Auto,
            evidence: self.evidence.clone(),
            confidence: Some(self.confidence),
            scorer: Some(RULE_SET),
            features: told.or_else(|| self.weak.map(|w| json!({ "weak": w.as_str() }))),
        }
    }
}

/// The only one of `hits` that is our song, the only one of those on our album, the only one with an id `told` of it, or
/// a [`Weak`] one (`super::songs`).
pub(super) fn the_one(ours: &Facts, hits: Vec<Record>, book: &AliasBook, told: &[String]) -> Option<Found> {
    let (mut fits, mut near) = (Vec::new(), Vec::new());
    for r in hits {
        let found =
            |record, confidence, evidence, weak| Found { record, confidence, evidence, by: None, weak, names: None };
        match best_recording(ours, std::slice::from_ref(&r), book) {
            Some((_, Verdict::Merge { confidence }, evidence)) => fits.push(found(r, confidence, evidence, None)),
            Some((_, Verdict::Review { confidence }, evidence)) if is_near(ours, &r) => {
                near.push(found(r, confidence.min(Weak::Near.at_most()), evidence, Some(Weak::Near)));
            }
            _ => {}
        }
    }
    if fits.is_empty() {
        fits = near;
    }
    if fits.len() < 2 {
        return fits.pop();
    }
    let only = |which: &dyn Fn(&Record) -> bool| {
        let mut all = fits.iter().enumerate().filter(|(_, f)| which(&f.record)).map(|(i, _)| i);
        all.next().filter(|_| all.next().is_none())
    };
    let album = ours.release_title.as_deref().map(|t| album_title(t).core_key());
    let on_album = |r: &Record| r.related(Related::Group).any(|g| Some(album_title(&g.name).core_key()) == album);
    if let Some(i) = only(&on_album) {
        return Some(fits.swap_remove(i));
    }
    let named = |r: &Record| told.iter().find(|id| r.reference.external_id() == *id || r.facts.isrcs.contains(id));
    if let Some(i) = only(&|r| named(r).is_some()) {
        let mut found = fits.swap_remove(i);
        found.by = named(&found.record).cloned();
        return Some(found);
    }
    main_one(ours, fits)
}

/// Whether only the length keeps this record from being our song, by a few seconds or because it tells none: exactly our artists by their ids,
/// and no ISRC of ours that it hasn't.
fn is_near(ours: &Facts, theirs: &Record) -> bool {
    let ids: BTreeSet<&str> = ours.artist_mbids.iter().map(String::as_str).collect();
    let a_little = |d: u64| d > SAME_LENGTH_MS && d <= REVIEW_LENGTH_MS;
    let apart = ours.length.map(|a| theirs.facts.length.is_none_or(|b| a_little(a.delta_ms(b))));
    ours.isrcs.is_empty() && !ids.is_empty() && artists_of(theirs) == ids && apart == Some(true)
}

/// The artists' ids in a record's credit.
fn artists_of(r: &Record) -> BTreeSet<&str> {
    r.related(Related::CreditedArtist).map(|a| a.reference.external_id()).collect()
}

/// Of records that all name the same artists, the one on the most albums, then the nearest to our length.
fn main_one(ours: &Facts, mut fits: Vec<Found>) -> Option<Found> {
    let artists = artists_of(&fits.first()?.record);
    if artists.is_empty() || fits.iter().any(|f| artists_of(&f.record) != artists) {
        return None;
    }
    let rank = |f: &Found| {
        let albums: BTreeSet<_> = f.record.related(Related::Group).map(|g| g.reference.external_id()).collect();
        let apart = ours.length.zip(f.record.facts.length).map_or(u64::MAX, |(a, b)| a.delta_ms(b));
        (Reverse(albums.len()), apart, f.record.reference.external_id().to_owned())
    };
    let i = (0..fits.len()).min_by_key(|i| rank(&fits[*i]))?;
    let mut found = fits.swap_remove(i);
    found.confidence = found.confidence.min(Weak::Doubles.at_most());
    found.weak = found.weak.or(Some(Weak::Doubles));
    Some(found)
}
