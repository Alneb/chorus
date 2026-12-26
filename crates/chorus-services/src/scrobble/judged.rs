//! What the links were judged to be, remembered while chorus runs. Comparing 11,000 of them took half a minute each
//! time the page to check them was opened (2026-12-26), and nearly nothing changes between two times.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::id::UserId;
use chorus_domain::listen::ListenText;
use chorus_domain::matching::{self, Candidate};
use chorus_domain::stream_match::{Aliases, Heard, heard};

/// A text against its song: what of the score decides, and [`heard()`] by the names as they stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Judged {
    pub value: f64,
    pub clear: bool,
    pub accepted: bool,
    /// `None`: not asked yet, the score was enough.
    heard: Option<Heard>,
}

impl Judged {
    pub fn new(text: &ListenText, song: &Candidate) -> Self {
        let score = matching::score(text, song);
        Self { value: score.value, clear: score.clear, accepted: score.accepted(), heard: None }
    }

    /// The longer look, once.
    pub fn heard(&mut self, text: &ListenText, song: &Candidate) -> Heard {
        *self.heard.get_or_insert_with(|| heard(text, song, &Aliases::default()))
    }
}

/// Everything the judgement rests on: any of it changed is judged anew.
pub(super) fn key(text: &ListenText, song: &Candidate) -> u64 {
    let mut h = DefaultHasher::new();
    (text.artist(), text.title(), text.release(), &text.release_artist, text.duration.map(|d| d.0)).hash(&mut h);
    (&song.titles, &song.artist, song.length.map(|d| d.0), &song.releases).hash(&mut h);
    h.finish()
}

/// By user, what the last look at their links found.
#[derive(Debug, Default)]
pub(super) struct Memory(Mutex<HashMap<UserId, Arc<HashMap<u64, Judged>>>>);

impl Memory {
    pub fn of(&self, user: UserId) -> Arc<HashMap<u64, Judged>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&user).cloned().unwrap_or_default()
    }

    /// Only what is linked now: what was before is forgotten.
    pub fn keep(&self, user: UserId, now: HashMap<u64, Judged>) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(user, Arc::new(now));
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::DurationMs;

    use super::*;

    #[test]
    fn whatever_the_judgement_rests_on_changes_the_key() {
        let text = |title: &str, album, secs: u64| {
            let mut t = ListenText::new("Marrow", title, album).unwrap();
            t.duration = Some(DurationMs(secs * 1000));
            t
        };
        let song = |title: &str, secs: u64| Candidate {
            titles: vec![title.into()],
            artist: "Marrow".into(),
            length: Some(DurationMs(secs * 1000)),
            releases: vec!["Bone Dry".into()],
        };
        let one = key(&text("Tide", None, 200), &song("Tide", 200));
        assert_eq!(one, key(&text("Tide", None, 200), &song("Tide", 200)));
        for other in [
            key(&text("Tide (Live)", None, 200), &song("Tide", 200)),
            key(&text("Tide", Some("Bone Dry"), 200), &song("Tide", 200)),
            key(&text("Tide", None, 201), &song("Tide", 200)),
            key(&text("Tide", None, 200), &song("Tides", 200)),
            key(&text("Tide", None, 200), &song("Tide", 260)),
        ] {
            assert_ne!(one, other);
        }
    }

    #[test]
    fn only_the_last_look_is_remembered() {
        let (memory, user) = (Memory::default(), UserId::from_raw(1));
        let same = Judged { value: 1.0, clear: true, accepted: true, heard: None };
        assert!(memory.of(user).is_empty());
        memory.keep(user, HashMap::from([(1, same)]));
        memory.keep(user, HashMap::from([(2, same)]));
        assert_eq!(memory.of(user).keys().collect::<Vec<_>>(), [&2]);
        assert!(memory.of(UserId::from_raw(2)).is_empty(), "another's");
    }
}
