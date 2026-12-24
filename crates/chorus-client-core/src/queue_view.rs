//! The queue as sections for every client (docs/design/SHUFFLE.md §UI): what already played,
//! now playing, "Next in queue" (the user's own) and "Next from: <context>", in the flat view's
//! order, so a row's entry keeps its flat index for the edits that use one.

use chorus_domain::queue::{ContextRef, Entry, Queue};
use chorus_domain::shuffle::Algorithm;

use crate::library::Library;

/// Which part of the queue a row is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// The context's tracks already played this pass.
    Played,
    Now,
    /// The user queue: plays before the rest of the context, never shuffled.
    Next,
    /// The rest of the context, in play order.
    From,
}

/// One row of the sectioned queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// A section's heading, with how many entries it holds.
    Heading { section: Section, count: usize },
    /// An entry and its index in [`Queue::entries`].
    Entry { section: Section, flat: usize, entry: Entry },
}

impl Row {
    pub const fn entry(self) -> Option<(usize, Entry)> {
        match self {
            Self::Entry { flat, entry, .. } => Some((flat, entry)),
            Self::Heading { .. } => None,
        }
    }
}

/// The queue's rows: each non-empty section's heading, then its entries.
pub fn rows(q: &Queue) -> Vec<Row> {
    let flat = q.entries();
    let current = q.current().and_then(|c| flat.iter().position(|e| e.id == c));
    let section_of = |i: usize, e: &Entry| match current {
        Some(c) if i < c => Section::Played,
        Some(c) if i == c => Section::Now,
        _ if q.user().iter().any(|u| u.id == e.id) => Section::Next,
        _ => Section::From,
    };
    let mut out = Vec::with_capacity(flat.len() + 4);
    let mut open: Option<(Section, usize)> = None;
    for (i, e) in flat.iter().enumerate() {
        let section = section_of(i, e);
        if open.is_none_or(|(s, _)| s != section) {
            if let Some((_, at)) = open {
                close(&mut out, at);
            }
            open = Some((section, out.len()));
            out.push(Row::Heading { section, count: 0 });
        }
        out.push(Row::Entry { section, flat: i, entry: *e });
    }
    if let Some((_, at)) = open {
        close(&mut out, at);
    }
    out
}

/// Count the entries after the heading at `at`.
fn close(out: &mut [Row], at: usize) {
    let n = out.len() - at - 1;
    if let Some(Row::Heading { count, .. }) = out.get_mut(at) {
        *count = n;
    }
}

/// A heading's text: "Next from: Abbey Road · ⇄ balanced (12)".
pub fn heading_line(section: Section, count: usize, context: &str, shuffle: Option<Algorithm>) -> String {
    match section {
        Section::Played => format!("Played ({count})"),
        Section::Now => "Now playing".to_owned(),
        Section::Next => format!("Next in queue ({count})"),
        Section::From => {
            let order = shuffle.map_or(String::new(), |a| format!(" · ⇄ {}", a.name()));
            format!("Next from: {context}{order} ({count})")
        }
    }
}

/// What a context is called: its album's, playlist's or artist's name, else what it is.
pub fn context_label(source: Option<&ContextRef>, library: &Library) -> String {
    let named = match source {
        Some(ContextRef::Album { id }) => {
            library.by_edition.get(id).and_then(|g| library.albums.get(g)).map(|a| a.title.clone())
        }
        Some(ContextRef::AlbumGroup { id }) => library.albums.get(id).map(|a| a.title.clone()),
        Some(ContextRef::Playlist { id }) => library.playlists.iter().find(|p| p.id == *id).map(|p| p.name.clone()),
        Some(ContextRef::Artist { id }) => library.artists.iter().find(|a| a.id == *id).map(|a| a.name.clone()),
        Some(ContextRef::Search { query }) => Some(format!("search “{query}”")),
        Some(ContextRef::Library { .. }) => Some("your library".to_owned()),
        Some(ContextRef::Liked) => Some("loved songs".to_owned()),
        Some(ContextRef::Mix) => Some("a radio".to_owned()),
        Some(ContextRef::Tracks) | None => None,
    };
    named.unwrap_or_else(|| match source {
        Some(ContextRef::Album { .. } | ContextRef::AlbumGroup { .. }) => "an album".to_owned(),
        Some(ContextRef::Playlist { .. }) => "a playlist".to_owned(),
        Some(ContextRef::Artist { .. }) => "an artist".to_owned(),
        _ => "chosen songs".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::TrackUid;
    use chorus_domain::queue::QueueOp;

    use super::*;
    use Section::{From, Next, Now, Played};

    fn ts(ns: &[u128]) -> Vec<TrackUid> {
        ns.iter().map(|n| TrackUid::from_u128(*n)).collect()
    }

    /// Rows as (section, track number), headings as (section, count + 1000).
    fn shape(q: &Queue) -> Vec<(Section, u128)> {
        rows(q)
            .into_iter()
            .map(|r| match r {
                Row::Heading { section, count } => (section, 1000 + count as u128),
                Row::Entry { section, entry, .. } => (section, entry.track.uuid().as_u128()),
            })
            .collect()
    }

    #[test]
    fn sections_follow_the_flat_order_and_count_their_entries() {
        let mut q = Queue::default();
        q.apply(QueueOp::PlayContext {
            source: ContextRef::Tracks,
            tracks: ts(&[1, 2, 3, 4]),
            start: Some(1),
            seed: 1,
        })
        .unwrap();
        q.apply(QueueOp::PlayNext { tracks: ts(&[9]) }).unwrap();
        assert_eq!(
            shape(&q),
            [
                (Played, 1001),
                (Played, 1),
                (Now, 1001),
                (Now, 2),
                (Next, 1001),
                (Next, 9),
                (From, 1002),
                (From, 3),
                (From, 4)
            ]
        );
        // Every entry row keeps its flat index.
        let flat = q.entries();
        for r in rows(&q) {
            if let Some((i, e)) = r.entry() {
                assert_eq!(flat[i], e);
            }
        }
    }

    #[test]
    fn an_empty_queue_has_no_rows_and_headings_read_well() {
        assert_eq!(rows(&Queue::default()), []);
        assert_eq!(
            heading_line(Section::From, 3, "Abbey Road", Some(Algorithm::Spread)),
            "Next from: Abbey Road · ⇄ balanced (3)"
        );
        assert_eq!(heading_line(Section::Next, 1, "", None), "Next in queue (1)");
        assert_eq!(context_label(Some(&ContextRef::Liked), &Library::default()), "loved songs");
        assert_eq!(context_label(None, &Library::default()), "chosen songs");
    }
}
