//! The scrobble-accounts popup [G-215] (TUI.md §Scrobble accounts): the user's accounts, each
//! switched on/off with Enter, retried with `r`, removed with `x` pressed twice; below them,
//! "connect ListenBrainz" (type or paste the token) and "link Last.fm" (open the page shown,
//! approve, then Enter again). The calls are client-core's (`account_settings`); this is the
//! popup's state and what its rows are.

use chorus_domain::id::ScrobbleAccountUid;
use chorus_wire::sinks::{LastFmStarted, SinkDto, SinkList};
use ratatui::widgets::ListState;

/// One row of the popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountRow {
    /// The account at this index of the list.
    Account(usize),
    ConnectListenBrainz,
    /// Shown when the server has a Last.fm API account and no link is waiting.
    LinkLastFm,
    /// A link was started: Enter asks whether it was approved.
    FinishLastFm,
}

#[derive(Debug, Default)]
pub struct Accounts {
    /// The accounts as the server last answered (`None` until read; online only).
    pub list: Option<Result<SinkList, String>>,
    pub rows: ListState,
    /// A ListenBrainz token being typed (keys go here while it is `Some`).
    pub token: Option<String>,
    /// A Last.fm link waiting for approval.
    pub lastfm: Option<LastFmStarted>,
    /// The account `x` was pressed on once; a second `x` on it removes it.
    pub confirm: Option<ScrobbleAccountUid>,
}

impl Accounts {
    pub fn accounts(&self) -> &[SinkDto] {
        match &self.list {
            Some(Ok(l)) => &l.accounts,
            _ => &[],
        }
    }

    /// The rows, top to bottom: the accounts, then what can be connected (nothing until the
    /// list was read: offline there is nothing to act on).
    pub fn rows(&self) -> Vec<AccountRow> {
        let Some(Ok(list)) = &self.list else { return Vec::new() };
        let mut rows: Vec<AccountRow> = (0..list.accounts.len()).map(AccountRow::Account).collect();
        rows.push(AccountRow::ConnectListenBrainz);
        if self.lastfm.is_some() {
            rows.push(AccountRow::FinishLastFm);
        } else if list.lastfm_available {
            rows.push(AccountRow::LinkLastFm);
        }
        rows
    }

    pub fn selected(&self) -> Option<AccountRow> {
        self.rows.selected().and_then(|i| self.rows().get(i).copied())
    }

    /// The selected account, if the selection is one.
    pub fn selected_account(&self) -> Option<&SinkDto> {
        match self.selected()? {
            AccountRow::Account(i) => self.accounts().get(i),
            AccountRow::ConnectListenBrainz | AccountRow::LinkLastFm | AccountRow::FinishLastFm => None,
        }
    }

    /// A new list from the server; the selection stays in range, a pending removal is dropped.
    pub fn arrived(&mut self, list: Result<SinkList, String>) {
        self.list = Some(list);
        self.confirm = None;
        let n = self.rows().len();
        reselect(&mut self.rows, n, 0);
    }

    /// `x`: the first press arms, a second on the same account answers it (and disarms).
    pub fn remove_pressed(&mut self) -> Removal {
        let Some(id) = self.selected_account().map(|s| s.id) else { return Removal::NotAnAccount };
        if self.confirm.take() == Some(id) {
            return Removal::Confirmed(id);
        }
        self.confirm = Some(id);
        Removal::Armed
    }
}

/// After a popup's list changed to `n` rows: keep the selection in range, start at `first`
/// when nothing was selected, select nothing when empty.
pub fn reselect(rows: &mut ListState, n: usize, first: usize) {
    let pick = match rows.selected() {
        _ if n == 0 => None,
        Some(i) => Some(i.min(n - 1)),
        None => Some(first.min(n - 1)),
    };
    rows.select(pick);
}

/// What a press of `x` means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    NotAnAccount,
    /// Asked once: say what a second press does.
    Armed,
    Confirmed(ScrobbleAccountUid),
}

#[cfg(test)]
mod tests {
    use chorus_domain::outbox::{AccountState, BaseUrl, Sink};

    use super::*;

    fn account(name: &str) -> SinkDto {
        SinkDto {
            id: ScrobbleAccountUid::from_u128(1),
            protocol: Sink::ListenBrainz,
            base_url: BaseUrl::parse("https://api.listenbrainz.org").unwrap(),
            user: "owner".into(),
            account_name: name.into(),
            enabled: true,
            state: AccountState::Active,
            last_error: None,
            last_ok_at: None,
            listens: Vec::new(),
            jobs: Vec::new(),
        }
    }

    #[test]
    fn rows_list_the_accounts_then_what_can_be_connected() {
        let mut a = Accounts::default();
        assert!(a.rows().is_empty(), "nothing to act on before the list is read");
        a.arrived(Ok(SinkList { accounts: vec![account("alice")], lastfm_available: false }));
        assert_eq!(a.rows(), [AccountRow::Account(0), AccountRow::ConnectListenBrainz]);
        assert_eq!(a.rows.selected(), Some(0));
        a.arrived(Ok(SinkList { accounts: vec![account("alice")], lastfm_available: true }));
        assert_eq!(a.rows().last(), Some(&AccountRow::LinkLastFm));
        a.lastfm = Some(LastFmStarted { url: "https://last.fm/auth".into(), token: "t".into() });
        assert_eq!(a.rows().last(), Some(&AccountRow::FinishLastFm));
        a.rows.select(Some(2));
        a.arrived(Ok(SinkList { accounts: Vec::new(), lastfm_available: false }));
        assert_eq!(a.rows.selected(), Some(1), "the selection stays in range");
        a.arrived(Err("offline".into()));
        assert_eq!(a.rows.selected(), None);
    }

    #[test]
    fn removing_takes_two_presses_on_the_same_account() {
        let mut a = Accounts::default();
        let bob = SinkDto { id: ScrobbleAccountUid::from_u128(2), ..account("bob") };
        a.arrived(Ok(SinkList { accounts: vec![account("alice"), bob], lastfm_available: false }));
        let (alice, bob) = (a.accounts()[0].id, a.accounts()[1].id);
        assert_eq!(a.remove_pressed(), Removal::Armed);
        a.rows.select(Some(1));
        assert_eq!(a.remove_pressed(), Removal::Armed, "another account arms again");
        assert_eq!(a.remove_pressed(), Removal::Confirmed(bob));
        a.rows.select(Some(0));
        assert_eq!(a.remove_pressed(), Removal::Armed);
        assert_eq!(a.remove_pressed(), Removal::Confirmed(alice));
        a.rows.select(Some(2));
        assert_eq!(a.remove_pressed(), Removal::NotAnAccount);
    }
}
