//! The Sources popup [G-304] (METADATA.md §11; the owner: "the interesting metadata of the server
//! is all hidden"): where each of a song's, album's or artist's values came from, what every
//! source says, the links to the sources' records; `x` lifts a wrong link, and on an album `m`
//! asks MusicBrainz for its edition (on a song: AcoustID for what it sounds like), Enter linking a
//! candidate. Online only.

use chorus_domain::id::{RecordingUid, ReleaseUid};
use chorus_domain::rating::TargetKind;
use chorus_wire::metadata::{CandidateDto, EntitySources, LookupOut, SourceLinkDto};
use ratatui::widgets::ListState;

/// What the popup is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    pub kind: TargetKind,
    /// The entity's uuid.
    pub id: String,
    /// For the title line.
    pub name: String,
    /// An album's shown edition: what `m` asks about and a candidate links to.
    pub edition: Option<ReleaseUid>,
}

impl About {
    /// The song it is about, if it is one.
    pub fn song(&self) -> Option<RecordingUid> {
        (self.kind == TargetKind::Recording).then(|| RecordingUid::parse(&self.id).ok()).flatten()
    }
}

/// One line of the popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// A field: its name, shown source, and whether its sources disagree.
    Field(usize),
    /// A claim of a field (field, claim).
    Claim(usize, usize),
    Link(usize),
    Candidate(usize),
}

#[derive(Debug, Default)]
pub struct Sources {
    pub about: Option<About>,
    /// As the server last answered (`None` while asking).
    pub explored: Option<Result<EntitySources, String>>,
    /// MusicBrainz's candidates for the edition, once asked.
    pub lookup: Option<Result<LookupOut, String>>,
    /// How many times each shown claim was said (by field, by claim): several files of an album
    /// say the same thing, and the popup shows it once (`×2`).
    pub times: Vec<Vec<usize>>,
    pub rows: ListState,
}

impl Sources {
    /// Open the popup about something new: nothing known yet.
    pub fn open(&mut self, about: About) {
        *self = Self { about: Some(about), ..Self::default() };
    }

    /// Every line, in order: fields with their claims, the links, the candidates.
    pub fn lines(&self) -> Vec<Line> {
        let mut out = Vec::new();
        if let Some(Ok(e)) = &self.explored {
            for (i, f) in e.fields.iter().enumerate() {
                out.push(Line::Field(i));
                out.extend((0..f.claims.len()).map(|j| Line::Claim(i, j)));
            }
            out.extend((0..e.links.len()).map(Line::Link));
        }
        out.extend((0..self.candidates().len()).map(Line::Candidate));
        out
    }

    pub fn candidates(&self) -> &[CandidateDto] {
        match &self.lookup {
            Some(Ok(l)) => &l.candidates,
            _ => &[],
        }
    }

    pub fn selected(&self) -> Option<Line> {
        self.rows.selected().and_then(|i| self.lines().get(i).copied())
    }

    /// The selected link, if a link line is selected.
    pub fn selected_link(&self) -> Option<&SourceLinkDto> {
        match (self.selected()?, &self.explored) {
            (Line::Link(i), Some(Ok(e))) => e.links.get(i),
            _ => None,
        }
    }

    /// The selected claim (its field's stored name and the claim), if a claim line is selected.
    pub fn selected_claim(&self) -> Option<(&str, &chorus_wire::metadata::ClaimDto)> {
        match (self.selected()?, &self.explored) {
            (Line::Claim(f, c), Some(Ok(e))) => {
                e.fields.get(f).and_then(|f| Some((f.field.as_str(), f.claims.get(c)?)))
            }
            _ => None,
        }
    }

    /// The selected candidate, if a candidate line is selected.
    pub fn selected_candidate(&self) -> Option<&CandidateDto> {
        match self.selected()? {
            Line::Candidate(i) => self.candidates().get(i),
            _ => None,
        }
    }

    pub fn arrived(&mut self, about: &About, explored: Result<EntitySources, String>) {
        if self.about.as_ref() != Some(about) {
            return; // the popup moved on
        }
        self.explored = Some(explored.map(|mut e| {
            self.times = e.fields.iter_mut().map(merge_repeats).collect();
            e
        }));
        self.reselect();
    }

    pub fn looked_up(&mut self, about: &About, found: Result<LookupOut, String>) {
        if self.about.as_ref() != Some(about) {
            return;
        }
        self.lookup = Some(found);
        // Show the answer: the first candidate, below everything else.
        let first = self.lines().iter().position(|l| matches!(l, Line::Candidate(_)));
        if first.is_some() {
            self.rows.select(first);
        }
        self.reselect();
    }

    fn reselect(&mut self) {
        let n = self.lines().len();
        crate::accounts::reselect(&mut self.rows, n, 0);
    }
}

/// Keep one of each claim a source said again (the same value, source and state); answers how
/// many times each kept one was said.
fn merge_repeats(field: &mut chorus_wire::metadata::FieldSources) -> Vec<usize> {
    let mut kept: Vec<chorus_wire::metadata::ClaimDto> = Vec::new();
    let mut times = Vec::new();
    for c in field.claims.drain(..) {
        let same = |k: &chorus_wire::metadata::ClaimDto| {
            k.value == c.value && k.source == c.source && k.superseded_at.is_some() == c.superseded_at.is_some()
        };
        if let Some(i) = kept.iter().position(same) {
            times[i] += 1;
        } else {
            kept.push(c);
            times.push(1);
        }
    }
    field.claims = kept;
    times
}
