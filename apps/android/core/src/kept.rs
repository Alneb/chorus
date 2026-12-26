//! The music kept on this phone: what was asked for, how much of it is here, what failed, and how much room it
//! may take. The files and the downloads are [`chorus_client_core::offline`]'s.

use std::sync::Arc;

use chorus_client_core::account_settings::quality_label;
use chorus_client_core::offline::{BUDGETS, Kept, OPUS, OfflineSettings, OfflineView, Pin, size_label};

use crate::app::Chorus;
use crate::shelf::{self, Shelf, count};
use crate::views::{Place, Song, Trouble};

/// Choices are places in their lists.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Downloads {
    /// "120 songs · 4.1 GB".
    pub line: String,
    pub songs: u32,
    pub kept: Vec<KeptHere>,
    /// Every loved song is asked for: from the press on, while `kept` waits for the downloads' next look.
    pub loved: bool,
    /// The size of what somebody asked to keep, which has no limit.
    pub chosen: String,
    /// The size of what nobody asked to keep: songs played lately and the next ones.
    pub loose: String,
    /// Those songs, the last played first.
    pub cached: Vec<Song>,
    /// They are kept at all, and up to how much.
    pub smart: bool,
    pub limits: Vec<String>,
    pub limit: u32,
    /// What is downloaded from now on.
    pub qualities: Vec<String>,
    pub quality: u32,
    pub failed: Vec<Failed>,
    pub problem: Option<String>,
}

/// Something the person asked to keep.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KeptHere {
    pub place: Place,
    pub title: String,
    pub covers: Vec<String>,
    pub songs: u32,
    pub here: u32,
    pub size: String,
}

/// A song that couldn't be downloaded.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Failed {
    pub title: String,
    pub why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KeepChoice {
    Smart { on: bool },
    Limit { which: u32 },
    Quality { which: u32 },
}

#[uniffi::export]
impl Chorus {
    pub fn downloads(&self) -> Option<Downloads> {
        let live = self.live()?;
        let view = live.session.offline.view();
        let shown = shown(&live.shelf(), &view.borrow());
        Some(shown)
    }

    pub async fn change_keeping(self: Arc<Self>, to: KeepChoice) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let now = live.session.offline.view().borrow().settings;
            live.session.offline.set(chosen(now, to)).await.map_err(Trouble::of)
        })
        .await
    }

    /// Delete what was kept by itself; what somebody chose stays.
    pub fn empty_cache(&self) {
        if let Some(live) = self.live() {
            live.session.offline.empty_cache();
        }
    }

    /// Try what failed again, now.
    pub fn retry_downloads(&self) {
        if let Some(live) = self.live() {
            live.session.offline.retry();
        }
    }
}

fn chosen(now: OfflineSettings, to: KeepChoice) -> OfflineSettings {
    fn at<T: Copy>(all: &[T], which: u32) -> Option<T> {
        all.get(usize::try_from(which).ok()?).copied()
    }
    match to {
        KeepChoice::Smart { on } => OfflineSettings { smart: on, ..now },
        KeepChoice::Limit { which } => {
            OfflineSettings { smart_bytes: at(&BUDGETS, which).unwrap_or(now.smart_bytes), ..now }
        }
        KeepChoice::Quality { which } => OfflineSettings { quality: at(&OPUS, which).unwrap_or(now.quality), ..now },
    }
}

fn shown(shelf: &Shelf, v: &OfflineView) -> Downloads {
    let one = |k: &Kept| {
        let place = shelf::pinned(k.pin);
        KeptHere {
            covers: shelf.playing(&place).map(|p| shelf.covers(&p.tracks)).unwrap_or_default(),
            place,
            title: k.title.clone(),
            songs: count(k.songs),
            here: count(k.here),
            size: size_label(k.bytes),
        }
    };
    // Asked for a moment ago: the downloads look at the library first, which takes them seconds.
    let new = shelf.pins.iter().filter(|p| !v.kept.iter().any(|k| k.pin == **p)).map(|pin| {
        let place = shelf::pinned(*pin);
        let weight = shelf.weigh(std::slice::from_ref(&place));
        KeptHere {
            covers: shelf.playing(&place).map(|p| shelf.covers(&p.tracks)).unwrap_or_default(),
            place,
            title: pin.title(&shelf.library),
            songs: weight.songs,
            here: weight.songs - weight.to_phone,
            size: size_label(0),
        }
    });
    let failed = |(track, why): &(_, String)| Failed {
        title: shelf.song(*track).map_or_else(|| "A song".to_owned(), |s| s.title),
        why: why.clone(),
    };
    let settings = v.settings;
    let limit = BUDGETS.iter().position(|b| *b >= settings.smart_bytes).unwrap_or(BUDGETS.len() - 1);
    Downloads {
        line: v.line(),
        songs: count(v.files),
        kept: v.kept.iter().map(one).chain(new).collect(),
        loved: shelf.pins.contains(&Pin::Loved),
        chosen: size_label(v.chosen_bytes()),
        loose: size_label(v.loose_bytes),
        cached: v.loose.iter().filter_map(|t| shelf.song(*t)).collect(),
        smart: settings.smart,
        limits: BUDGETS.iter().map(|b| size_label(*b)).collect(),
        limit: count(limit),
        qualities: OPUS.iter().map(|q| quality_label(*q)).collect(),
        quality: count(OPUS.iter().position(|q| *q == settings.quality).unwrap_or(0)),
        failed: v.failed.iter().map(failed).collect(),
        problem: v.problem.clone(),
    }
}

/// What a press on "keep" comes to when no song has to come for it: nothing would be seen to happen. `None`: some have.
pub fn at_once(shelf: &Shelf, pin: Pin) -> Option<String> {
    let place = shelf::pinned(pin);
    let weight = shelf.weigh(std::slice::from_ref(&place));
    match (weight.songs, weight.to_phone, pin) {
        (0, _, Pin::Loved) => Some("You love no song yet. Each one you love from now on is kept.".to_owned()),
        (0, ..) => Some("There is no song in it yet. Those that come are kept.".to_owned()),
        (1, 0, _) => Some("It is on this phone already, and stays.".to_owned()),
        (n, 0, _) => Some(format!("All {n} songs are on this phone already, and stay.")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    /// The owner's switch stayed off after the press, though every loved song was coming.
    #[test]
    fn the_switch_of_the_loved_songs_moves_with_the_press() {
        let mut shelf = crate::shelf::tests::shelf();
        let loved = |s: &Shelf| shown(s, &OfflineView::default()).loved;
        shelf.pin(&[Pin::Loved], true);
        assert!(loved(&shelf));
        shelf.pin(&[Pin::Loved], false);
        assert!(!loved(&shelf));
    }

    /// The page said "Nothing you chose yet" under a switch that was on, until the downloads had read the library.
    #[test]
    fn what_was_just_asked_for_is_listed_and_counted_at_once() {
        let mut shelf = crate::shelf::tests::shelf();
        shelf.pin(&[Pin::Loved], true);
        let d = shown(&shelf, &OfflineView::default());
        assert_eq!((d.kept.len(), d.kept[0].title.as_str()), (1, "Loved songs"));
        assert_eq!((d.kept[0].songs, d.kept[0].here), (1, 0));
        assert_eq!(at_once(&shelf, Pin::Loved), None, "a song has to come");
        let looked = vec![Kept { pin: Pin::Loved, title: "Loved songs".into(), songs: 1, here: 1, bytes: 4_000_000 }];
        assert_eq!(shown(&shelf, &OfflineView { kept: looked, ..OfflineView::default() }).kept.len(), 1, "once");

        let here: std::collections::HashSet<_> = shelf.songs_of(&[Place::Loved]).into_iter().collect();
        shelf.here = Arc::new(here);
        assert!(at_once(&shelf, Pin::Loved).unwrap().contains("already"));
        assert!(at_once(&Shelf::default(), Pin::Loved).unwrap().contains("no song yet"));
    }

    /// The owner, 2026-12-26: the cache said how large it was, and never what was in it.
    #[test]
    fn the_cache_lists_its_songs() {
        let view = OfflineView { loose: Arc::new(vec![Uid::from_u128(1)]), ..OfflineView::default() };
        let d = shown(&crate::shelf::tests::shelf(), &view);
        assert_eq!(d.cached.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["The Zebra"]);
    }

    #[test]
    fn what_is_kept_has_its_page_and_what_failed_its_name() {
        let view = OfflineView {
            kept: vec![Kept { pin: Pin::Loved, title: "Loved songs".into(), songs: 1, here: 0, bytes: 0 }],
            failed: vec![(Uid::from_u128(1), "cut".into())],
            ..OfflineView::default()
        };
        let d = shown(&crate::shelf::tests::shelf(), &view);
        assert_eq!((d.kept[0].place.clone(), d.kept[0].covers.len()), (Place::Loved, 1));
        assert_eq!((d.failed[0].title.as_str(), d.quality), ("The Zebra", 0));
        let limited = chosen(view.settings, KeepChoice::Limit { which: 0 });
        assert_eq!(shown(&crate::shelf::tests::shelf(), &OfflineView { settings: limited, ..view }).limit, 0);
    }
}
