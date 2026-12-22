//! The popups that list and change something: accounts, listen imports, deleted imports, the
//! journal, what others wrote (read-only), listens and sources.

use chorus_client_core::player::Command;
use chorus_domain::id::{ReleaseUid, TrackUid};
use chorus_domain::queue::QueueOp;
use chorus_domain::rating::TargetKind;

use super::{App, Overlay, View};
use crate::accounts::AccountRow;
use crate::action::{Action, Scope};
use crate::imports::ImportRow;
use crate::journal::{About as JournalAbout, Book};
use crate::listens::{Item as ListenItem, Shelf};
use crate::reading::Topic;
use crate::sources::{About, Line as SourceLine};

impl App {
    pub(super) fn open_accounts(&mut self) {
        self.overlay = Some(Overlay::Accounts);
        self.accounts.confirm = None;
        self.services.load_sinks();
    }

    /// Enter in the accounts popup: switch an account on/off, or start connecting one.
    pub(super) fn activate_account(&mut self) {
        let Some(row) = self.accounts.selected() else { return };
        match row {
            AccountRow::Account(_) => {
                let Some(s) = self.accounts.selected_account() else { return };
                self.services.set_sink_enabled(s.id, !s.enabled);
            }
            AccountRow::ConnectListenBrainz => self.accounts.token = Some(String::new()),
            AccountRow::LinkLastFm => self.services.start_lastfm(),
            AccountRow::FinishLastFm => {
                if let Some(l) = &self.accounts.lastfm {
                    self.services.finish_lastfm(l.token.clone());
                }
            }
        }
    }

    pub(super) fn open_imports(&mut self) {
        self.overlay = Some(Overlay::Imports);
        self.services.watch_imports();
    }

    /// Enter in the imports popup: on the start row, ask for the path; on an import, re-read.
    pub(super) fn activate_import(&mut self) {
        match self.imports.selected() {
            Some(ImportRow::Start) => self.imports.path = Some(String::new()),
            Some(ImportRow::Import(_)) => self.services.watch_imports(),
            None => {}
        }
    }

    pub(super) fn open_deleted(&mut self) {
        self.overlay = Some(Overlay::Deleted);
        self.services.load_deleted();
    }

    /// Enter in the deleted-imports popup: let the selected playlist come back.
    pub(super) fn restore_deleted(&mut self) {
        if let Some(d) = self.deleted.selected() {
            self.services.restore_import(d.source.clone(), d.name.clone());
        }
    }

    // ---- the Journal popup [G-132] ----

    pub(super) fn open_journal(&mut self, book: Book) {
        self.journal.open(book);
        self.overlay = Some(Overlay::Journal);
        self.services.load_journal(book);
    }

    /// Enter (`verdict` None): undo the selected change or event; `y`/`n`: decide the selected
    /// review item. A line that can't be acted on says why.
    pub(super) fn journal_act(&mut self, verdict: Option<chorus_domain::curation::Verdict>) {
        let Some(entry) = self.journal.selected() else { return };
        let about = entry.about;
        let refusal = match (about, verdict) {
            (JournalAbout::Mark(_, false) | JournalAbout::Event(_, false), None) => {
                Some("that can't be undone (already undone, or nothing to undo)")
            }
            (JournalAbout::Review(_, false), _) => Some("that question can't be decided any more"),
            (JournalAbout::Mark(..) | JournalAbout::Event(..), Some(_)) => Some("y and n decide review items"),
            _ => None,
        };
        if let Some(why) = refusal {
            return self.say(why.into());
        }
        self.services.journal_act(self.journal.book, about, verdict);
    }

    // ---- read-only lines [G-304] ----

    /// The read-only popup, from Settings (Esc closes it).
    pub(super) fn open_reading(&mut self, topic: Topic, title: String) {
        if topic == Topic::Sources {
            self.services.load_source_statuses();
        }
        self.reading.open(topic, title, None);
        self.overlay = Some(Overlay::Reading);
    }

    /// `o` in the Sources popup: the selected link's record (read from the source's copy), or a
    /// candidate's (already here). Esc comes back to Sources.
    pub(super) fn open_source_record(&mut self) {
        if let Some(c) = self.sources.selected_candidate() {
            let (r, lines) = (c.record.record.clone(), chorus_client_core::sources::record_lines(&c.record));
            let title = format!("{} record (a candidate)", r.source.as_str());
            self.reading.open(Topic::Record(r.clone()), title, Some(Overlay::Sources));
            self.reading.arrived(&Topic::Record(r), Ok(lines));
        } else if let Some(l) = self.sources.selected_link() {
            let r = l.record.clone();
            let title = format!("{} {} record", r.source.as_str(), r.kind.replace('_', " "));
            self.reading.open(Topic::Record(r.clone()), title, Some(Overlay::Sources));
            self.services.load_record(r);
        } else {
            return self.say("o opens a link's or a candidate's record: select one".into());
        }
        self.overlay = Some(Overlay::Reading);
    }

    // ---- the Listens popup [G-086] ----

    pub(super) fn open_listens(&mut self, which: Shelf) {
        self.listens.open(which);
        self.overlay = Some(Overlay::Listens);
        self.services.load_listens(which);
    }

    /// Enter: on an unlinked text, list the library's candidates; on a candidate, link it.
    pub(super) fn activate_listen(&mut self) {
        let Some(line) = self.listens.selected() else { return };
        match line.item.clone() {
            ListenItem::Text { key, artist, title } => {
                self.say(format!("searching the library for {artist} \u{2014} {title}…"));
                self.services.find_candidates(key, artist, title);
            }
            ListenItem::Heard(song) => self.play_heard(song),
            item @ ListenItem::Candidate { .. } => self.services.listens_act(self.listens.shelf, Some(item)),
            ListenItem::Listen(_) | ListenItem::Suspect { .. } => {
                let key = self.keymap.first(Scope::Listens, Action::ListenRemove).unwrap_or_else(|| "x".into());
                self.say(format!("{key} deletes a listen (twice) or unlinks a doubtful link"));
            }
        }
    }

    /// The most played songs from this one on (those this device's library holds).
    pub(super) fn play_heard(&mut self, song: TrackUid) {
        let tracks: Vec<TrackUid> = self.listens.heard().filter(|t| self.library.tracks.contains_key(t)).collect();
        let Some(start) = tracks.iter().position(|t| *t == song) else {
            return self.say("this song isn't in the library here yet".into());
        };
        self.services.player(Command::Edit(QueueOp::Replace { tracks, start }));
    }

    /// `x`: a listen is deleted on the second press; a doubtful link is unlinked for good.
    pub(super) fn remove_listen(&mut self) {
        let Some(line) = self.listens.selected() else { return };
        match line.item.clone() {
            ListenItem::Listen(id) if self.listens.confirm != Some(id) => {
                self.listens.confirm = Some(id);
                let key = self.keymap.first(Scope::Listens, Action::ListenRemove).unwrap_or_else(|| "x".into());
                self.say(format!("{key} again deletes this listen (and where it was scrobbled, when allowed)"));
            }
            item @ (ListenItem::Listen(_) | ListenItem::Suspect { .. }) => {
                self.listens.confirm = None;
                self.services.listens_act(self.listens.shelf, Some(item));
            }
            ListenItem::Heard(_) | ListenItem::Text { .. } | ListenItem::Candidate { .. } => {}
        }
    }

    // ---- the Sources popup [G-304] ----

    /// `M`: the open page's sources (song, album edition, artist), else the selected or playing song's.
    pub(super) fn open_sources(&mut self) {
        let about = match (self.view, self.page().map(|p| &p.kind)) {
            (View::Page, Some(crate::page::Kind::Song(s))) => {
                Some(about(TargetKind::Recording, s.id.to_string(), &s.title, None))
            }
            // The shown edition: its date, country, barcode, and what a MusicBrainz release links to.
            (View::Page, Some(crate::page::Kind::Album(a))) => Some(match a.shown {
                Some(e) => about(TargetKind::Release, e.to_string(), &a.title, Some(e)),
                None => about(TargetKind::ReleaseGroup, a.id.to_string(), &a.title, None),
            }),
            (View::Page, Some(crate::page::Kind::Artist(a))) => {
                Some(about(TargetKind::Artist, a.id.to_string(), &a.name, None))
            }
            _ => self
                .mark_target("show the sources of")
                .and_then(|t| self.track(t))
                .map(|t| about(TargetKind::Recording, t.recording.to_string(), &t.title, None)),
        };
        let Some(about) = about else { return };
        self.sources.open(about.clone());
        self.overlay = Some(Overlay::Sources);
        self.services.load_sources(about);
    }

    /// `x` on a link: "this match is wrong".
    pub(super) fn unlink_source(&mut self) {
        let (Some(about), Some(link)) = (self.sources.about.clone(), self.sources.selected_link()) else {
            return self.say("select a link to unlink".into());
        };
        let target = (about.kind, about.id.clone());
        self.services.relink(about, target, Err(link.record.source));
    }

    /// `m` on an album: ask MusicBrainz about its shown edition; on a song: ask AcoustID.
    pub(super) fn lookup_edition(&mut self) {
        let Some(about) = self.sources.about.clone() else { return };
        let Some(edition) = about.edition else {
            let Some(song) = about.song() else {
                return self.say("asking works for a song or an album's page".into());
            };
            self.say("asking AcoustID what it sounds like…".into());
            return self.services.lookup_sound(about, song);
        };
        self.say("asking MusicBrainz (one request a second)…".into());
        self.services.lookup_edition(about, edition);
    }

    /// Enter on a claim: use its value; on a candidate: link the album's edition to it.
    pub(super) fn link_candidate(&mut self) {
        if let (Some(about), Some((field, claim))) = (self.sources.about.clone(), self.sources.selected_claim()) {
            let ask = chorus_wire::metadata::UseClaimIn { source: claim.source, value: claim.value.clone() };
            return self.services.use_claim(about, field.to_owned(), ask);
        }
        let (Some(about), Some(c)) = (self.sources.about.clone(), self.sources.selected_candidate()) else {
            if matches!(self.sources.selected(), Some(SourceLine::Link(_))) {
                let key = self.keymap.first(Scope::Sources, Action::SourceUnlink).unwrap_or_else(|| "x".into());
                self.say(format!("{key} unlinks; Enter links a candidate"));
            }
            return;
        };
        let record = c.record.record.clone();
        let target = match (about.edition, about.song()) {
            (Some(edition), _) => (TargetKind::Release, edition.to_string()),
            (None, Some(song)) => (TargetKind::Recording, song.to_string()),
            (None, None) => return,
        };
        self.services.relink(about, target, Ok(record));
    }
}

/// What the Sources popup is about.
fn about(kind: TargetKind, id: String, name: &str, edition: Option<ReleaseUid>) -> About {
    About { kind, id, name: name.to_owned(), edition }
}
