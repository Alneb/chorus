//! The sources explorer (docs/design/METADATA.md §11): where each of an entity's values came from,
//! what every source says, its links to the sources' records, and correcting them.
//!
//! Online-only reads (§17 Q7: the full claim lists are large and only needed to explore or
//! correct; the mirror keeps the shown values). Linking and unlinking need scope `curate`.

use chorus_domain::rating::TargetKind;
use chorus_domain::source::Source;
use chorus_wire::metadata::{
    EntitySources, LookupIn, LookupOut, RecordDto, RecordRefDto, SourceLinkIn, SourceLinkOut, SourceStatus, UseClaimIn,
};
use reqwest::Method;

use crate::api::{Api, Failure};

impl Api {
    /// Every field some source spoke about, with each claim, and the entity's links. `id` is the
    /// uuid of a recording, album (release group), edition (release) or artist, as `kind` says.
    pub async fn entity_sources(&self, kind: TargetKind, id: &str) -> Result<EntitySources, Failure> {
        self.get(&format!("api/metadata/{}/{id}/sources", kind.as_str())).await
    }

    /// Link the entity to a source's record by hand (curate).
    pub async fn link_entity_source(
        &self,
        kind: TargetKind,
        id: &str,
        record: RecordRefDto,
    ) -> Result<SourceLinkOut, Failure> {
        let path = format!("api/metadata/{}/{id}/links", kind.as_str());
        self.send(Method::POST, &path, Some(&SourceLinkIn { record })).await
    }

    /// "This match is wrong": lift the entity's links to `source`, for good (curate).
    pub async fn unlink_entity_source(
        &self,
        kind: TargetKind,
        id: &str,
        source: Source,
    ) -> Result<SourceLinkOut, Failure> {
        let path = format!("api/metadata/{}/{id}/links/{}", kind.as_str(), source.as_str());
        self.send::<(), _>(Method::DELETE, &path, None).await
    }

    /// "Use this value": the field takes the source's current value as a manual edit (curate);
    /// the entity's sources afterwards.
    pub async fn use_entity_claim(
        &self,
        kind: TargetKind,
        id: &str,
        field: &str,
        claim: &UseClaimIn,
    ) -> Result<EntitySources, Failure> {
        let path = format!("api/metadata/{}/{id}/fields/{field}/use", kind.as_str());
        self.send(Method::POST, &path, Some(claim)).await
    }

    /// A source's own record, normalised for display (asked for now when the server's copy is old).
    pub async fn metadata_record(&self, record: &RecordRefDto) -> Result<RecordDto, Failure> {
        let path = format!("api/metadata/records/{}/{}/{}", record.source.as_str(), record.kind, record.external_id);
        self.get(&path).await
    }

    /// Ask one source now: about one of our editions (candidates judged against it) or about a
    /// typed query. Nothing is linked.
    pub async fn metadata_lookup(&self, ask: &LookupIn) -> Result<LookupOut, Failure> {
        self.send(Method::POST, "api/metadata/lookup", Some(ask)).await
    }

    /// Every source that has said something or is on, with its counts.
    pub async fn metadata_sources(&self) -> Result<Vec<SourceStatus>, Failure> {
        self.get("api/metadata/sources").await
    }
}

/// One source's state, as a line: "musicbrainz · on · 1204 claims (12 superseded) · 340 linked ·
/// 3 refused · 88 records · 2 to review".
pub fn source_status_line(s: &SourceStatus) -> String {
    let mut parts = vec![s.source.as_str().to_owned(), if s.on { "on" } else { "off" }.to_owned()];
    let superseded =
        if s.superseded_claims > 0 { format!(" ({} superseded)", s.superseded_claims) } else { String::new() };
    parts.push(format!("{} claims{superseded}", s.claims));
    for (n, what) in
        [(s.linked, "linked"), (s.refused, "refused"), (s.records, "records"), (s.open_reviews, "to review")]
    {
        if n > 0 {
            parts.push(format!("{n} {what}"));
        }
    }
    parts.join(" · ")
}

/// A source's record as lines to read: what it says about the thing, its tracks, the records it
/// names, and its page on the source's site.
pub fn record_lines(r: &RecordDto) -> Vec<String> {
    let mut out = vec![facts_line(&r.facts)];
    let ids: Vec<String> = [
        r.facts.mbid.as_ref().map(|m| format!("MBID {m}")),
        r.facts.barcode.as_ref().map(|b| format!("barcode {b}")),
        (!r.facts.isrcs.is_empty()).then(|| format!("ISRC {}", r.facts.isrcs.join(", "))),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !ids.is_empty() {
        out.push(ids.join(" · "));
    }
    if !r.tracks.is_empty() {
        out.push(format!("Tracks ({})", r.tracks.len()));
        out.extend(r.tracks.iter().enumerate().map(|(i, t)| {
            let n = t.track_position.map_or(i + 1, |p| p as usize);
            let disc = t.disc.filter(|d| *d > 1).map(|d| format!("{d}-")).unwrap_or_default();
            format!("  {disc}{n}. {}", facts_line(t))
        }));
    }
    if !r.related.is_empty() {
        out.push("Related".to_owned());
        out.extend(r.related.iter().map(|x| {
            let as_ = x.credited_as.as_ref().map(|c| format!(" (as {c})")).unwrap_or_default();
            format!("  {}: {}{as_}", x.relation.replace('_', " "), x.name)
        }));
    }
    out.extend(r.url.iter().cloned());
    out
}

/// "Rounds — Four Tet · 2003 · 3:20": the title, credit, date and length a record states.
fn facts_line(f: &chorus_wire::metadata::FactsDto) -> String {
    let title = f.title.as_deref().unwrap_or("(no title)");
    let mut line = match &f.credit {
        Some(c) => format!("{title} \u{2014} {c}"),
        None => title.to_owned(),
    };
    for part in [f.date.clone(), f.length_ms.map(crate::format::clock)].into_iter().flatten() {
        line.push_str(" · ");
        line.push_str(&part);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_wire::metadata::{FactsDto, RelatedDto};

    #[test]
    fn a_status_names_only_what_the_source_has() {
        let s = SourceStatus {
            source: Source::MusicBrainz,
            on: true,
            claims: 10,
            superseded_claims: 0,
            linked: 2,
            refused: 0,
            records: 3,
            open_reviews: 0,
        };
        assert_eq!(source_status_line(&s), "musicbrainz · on · 10 claims · 2 linked · 3 records");
    }

    #[test]
    fn a_record_reads_as_facts_tracks_related_and_its_page() {
        let facts =
            |title: &str, ms: Option<u64>| FactsDto { title: Some(title.into()), length_ms: ms, ..FactsDto::default() };
        let reference = RecordRefDto { source: Source::MusicBrainz, kind: "release".into(), external_id: "x".into() };
        let r = RecordDto {
            record: reference.clone(),
            facts: FactsDto {
                credit: Some("Four Tet".into()),
                date: Some("2003".into()),
                barcode: Some("123".into()),
                ..facts("Rounds", None)
            },
            tracks: vec![facts("Hands", Some(200_000))],
            stated: vec![],
            related: vec![RelatedDto {
                relation: "credited_artist".into(),
                record: reference,
                name: "Four Tet".into(),
                credited_as: None,
            }],
            url: Some("https://musicbrainz.org/release/x".into()),
        };
        assert_eq!(
            record_lines(&r),
            [
                "Rounds \u{2014} Four Tet · 2003",
                "barcode 123",
                "Tracks (1)",
                "  1. Hands · 3:20",
                "Related",
                "  credited artist: Four Tet",
                "https://musicbrainz.org/release/x",
            ]
        );
    }
}
