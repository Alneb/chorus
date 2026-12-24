//! Discogs' pages for the phone: an album with its editions, an artist, a label. Asked for each time: its terms let
//! nobody keep them.

use std::sync::Arc;

use chorus_wire::discogs::{DiscogsFact, DiscogsList, DiscogsPage, DiscogsRef, DiscogsTrack};

use crate::app::Chorus;
use crate::views::Trouble;

/// A name, and the page it leads to when it has one (`artist/1`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Named {
    pub name: String,
    pub at: Option<String>,
    /// A catalogue number, or the songs a credit is for; may be empty.
    pub note: String,
}

/// "Label": Quay, QUAY 01.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Known {
    pub what: String,
    pub values: Vec<Named>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Printed {
    /// "A1"; empty for a heading.
    pub position: String,
    pub title: String,
    pub length: String,
    /// "Voice Guest · Mixed By Ada Moor"; may be empty.
    pub credits: String,
    pub heading: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Record {
    pub title: String,
    /// "Album", "Edition", "Artist", "Label".
    pub kind: String,
    pub by: Vec<Named>,
    /// Its page at discogs.com.
    pub url: String,
    pub facts: Vec<Known>,
    pub text: String,
    pub tracks: Vec<Printed>,
    pub credits: Vec<Known>,
    /// What [`Chorus::discogs_list`] holds: "Editions", "Records". `None`: it has none.
    pub list: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecordRow {
    pub at: String,
    pub title: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecordRows {
    pub rows: Vec<RecordRow>,
    /// The next page's number, if there is more.
    pub next: Option<u32>,
}

#[uniffi::export]
impl Chorus {
    /// The page at `at`: `master/7`, `release/42`, `artist/1`, `label/3`.
    pub async fn discogs(self: Arc<Self>, at: String) -> Result<Record, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            Ok(record(live.session.client.api().discogs_page(&at).await.map_err(Trouble::of)?))
        })
        .await
    }

    /// The editions or records under it, from page 1. `search/<words>`: what the words find.
    pub async fn discogs_list(self: Arc<Self>, at: String, page: u32) -> Result<RecordRows, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            Ok(match at.strip_prefix("search/") {
                Some(words) => rows(api.discogs_search(words, page).await.map_err(Trouble::of)?, true),
                None => rows(api.discogs_list(&at, page).await.map_err(Trouble::of)?, false),
            })
        })
        .await
    }
}

fn record(p: DiscogsPage) -> Record {
    Record {
        kind: kind(&p.at).to_owned(),
        title: p.title,
        by: p.by.into_iter().map(named).collect(),
        url: p.url,
        facts: p.facts.into_iter().map(known).collect(),
        text: p.text.unwrap_or_default(),
        tracks: p.tracks.into_iter().map(printed).collect(),
        credits: p.credits.into_iter().map(known).collect(),
        list: p.list,
    }
}

/// `mixed`: they are of several kinds, so each says which.
fn rows(l: DiscogsList, mixed: bool) -> RecordRows {
    let row = |r: chorus_wire::discogs::DiscogsRow| {
        let note = match (mixed, r.note.is_empty()) {
            (true, false) => format!("{} · {}", kind(&r.at), r.note),
            (true, true) => kind(&r.at).to_owned(),
            (false, _) => r.note,
        };
        RecordRow { note, at: r.at, title: r.title }
    };
    RecordRows { rows: l.items.into_iter().map(row).collect(), next: l.next }
}

fn named(r: DiscogsRef) -> Named {
    Named { name: r.name, at: r.at, note: r.note.unwrap_or_default() }
}

fn known(f: DiscogsFact) -> Known {
    Known { what: f.what, values: f.values.into_iter().map(named).collect() }
}

fn printed(t: DiscogsTrack) -> Printed {
    let credit = |f: DiscogsFact| {
        let names: Vec<String> = f.values.into_iter().map(|v| v.name).collect();
        format!("{} {}", f.what, names.join(", "))
    };
    Printed {
        credits: t.credits.into_iter().map(credit).collect::<Vec<_>>().join(" · "),
        position: t.position,
        title: t.title,
        length: t.length.unwrap_or_default(),
        heading: t.heading,
    }
}

fn kind(at: &str) -> &'static str {
    match at.split('/').next() {
        Some("master") => "Album",
        Some("release") => "Edition",
        Some("artist") => "Artist",
        _ => "Label",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_rows_say_what_they_are() {
        let of = |at: &str, note: &str| chorus_wire::discogs::DiscogsRow {
            at: at.into(),
            title: "Low Water".into(),
            note: note.into(),
        };
        let list = DiscogsList { items: vec![of("master/7", "1994"), of("artist/1", "")], next: Some(2) };
        let notes = |mixed| rows(list.clone(), mixed).rows.into_iter().map(|r| r.note).collect::<Vec<_>>();
        assert_eq!(notes(true), ["Album · 1994", "Artist"]);
        assert_eq!(notes(false), ["1994", ""]);
    }
}
