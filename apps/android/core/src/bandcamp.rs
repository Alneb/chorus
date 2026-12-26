//! What the person bought on Bandcamp [G-219]: the account there, its purchases, and bringing them into the library.
//! It is connected on the web: the sign-in is copied from a browser on a computer.

use std::sync::Arc;

use chorus_wire::bandcamp::{BandcampDto, PurchaseDto, PurchaseState};

use crate::app::Chorus;
use crate::live::unix_now;
use crate::views::Trouble;

/// The account, and what was bought with it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Bandcamp {
    /// Its name there.
    pub name: String,
    /// What is bought from now on comes by itself.
    pub automatic: bool,
    pub looked_at: Option<i64>,
    /// Why nothing comes from there now, and what happens next.
    pub trouble: Option<String>,
    /// How many can be brought here.
    pub left: u32,
    /// Something is on its way: worth asking again soon.
    pub busy: bool,
    /// The last found first.
    pub purchases: Vec<Purchase>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Purchase {
    /// What `fetch_purchases` takes.
    pub id: String,
    pub title: String,
    pub artist: String,
    /// How far it is; empty for one that only could be brought.
    pub says: String,
    /// What a press on it is called; none while it is on its way.
    pub act: Option<String>,
}

#[uniffi::export]
impl Chorus {
    /// `None`: no account is connected.
    pub async fn bandcamp(self: Arc<Self>) -> Result<Option<Bandcamp>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            match live.session.client.api().bandcamp().await {
                Ok(mine) => Ok(Some(shown(mine, unix_now().0))),
                Err(e) if e.is_not_found() => Ok(None),
                Err(e) => Err(Trouble::asking(&e)),
            }
        })
        .await
    }

    /// Whether what is bought from now on comes by itself.
    pub async fn set_bandcamp(self: Arc<Self>, automatic: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            live.session.client.api().set_bandcamp(automatic).await.map(|_| ()).map_err(|e| Trouble::asking(&e))
        })
        .await
    }

    /// Bring these into the library, or (`None`) all that aren't there.
    pub async fn fetch_purchases(self: Arc<Self>, purchases: Option<Vec<String>>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            live.session.client.api().fetch_purchases(purchases).await.map(|_| ()).map_err(|e| Trouble::asking(&e))
        })
        .await
    }
}

/// The words are the web's (`Bandcamp.svelte`).
fn shown(mine: BandcampDto, now: i64) -> Bandcamp {
    let on_its_way = |p: &PurchaseDto| p.state == PurchaseState::Waiting && p.reason.is_none();
    let open = |p: &&PurchaseDto| matches!(p.state, PurchaseState::There | PurchaseState::Failed);
    Bandcamp {
        busy: mine.purchases.iter().any(on_its_way) || (mine.looked_at.is_none() && mine.failure.is_none()),
        left: crate::shelf::count(mine.purchases.iter().filter(open).count()),
        trouble: mine.failure.map(|why| match mine.next_look_at {
            Some(at) => format!("Nothing comes from Bandcamp now: {why}.{}", again(at, now)),
            None => format!("Nothing comes from Bandcamp now: {why}. Connect it again on the web."),
        }),
        name: mine.name,
        automatic: mine.automatic,
        looked_at: mine.looked_at,
        purchases: mine.purchases.into_iter().map(|p| purchase(p, now)).collect(),
    }
}

fn purchase(p: PurchaseDto, now: i64) -> Purchase {
    let (stands, act) = match p.state {
        PurchaseState::There => ("", Some("Get")),
        PurchaseState::Waiting => ("On its way", None),
        PurchaseState::Done => ("In your library", Some("Get again")),
        PurchaseState::Failed => ("It didn’t come", Some("Try again")),
    };
    Purchase {
        says: match (p.reason, p.state) {
            (None, _) => stands.to_owned(),
            (Some(why), PurchaseState::Waiting) => {
                format!("Not yet: {why}.{}", p.next_try_at.map(|at| again(at, now)).unwrap_or_default())
            }
            (Some(why), PurchaseState::There) => why,
            (Some(why), _) => format!("{stands}: {why}"),
        },
        act: act.map(str::to_owned),
        id: p.id,
        title: if p.title.is_empty() { "A purchase without a name".to_owned() } else { p.title },
        artist: p.artist,
    }
}

fn again(at: i64, now: i64) -> String {
    match at.saturating_sub(now) / 60_000 {
        ..1 => " chorus tries again soon.".to_owned(),
        minutes @ 1..90 => format!(" chorus tries again in {minutes} min."),
        minutes => format!(" chorus tries again in {} h.", (minutes + 30) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bought(state: PurchaseState, reason: Option<&str>, next_try_at: Option<i64>) -> PurchaseDto {
        PurchaseDto {
            id: "p1".into(),
            artist: "Somebody".into(),
            title: String::new(),
            state,
            reason: reason.map(Into::into),
            next_try_at,
        }
    }

    fn mine(purchases: Vec<PurchaseDto>) -> BandcampDto {
        BandcampDto {
            name: "somebody".into(),
            automatic: false,
            looked_at: Some(1),
            next_look_at: None,
            failure: None,
            purchases,
        }
    }

    #[test]
    fn a_purchase_says_how_far_it_is_and_what_can_be_done() {
        let said = |state, reason, next| {
            let p = purchase(bought(state, reason, next), 0);
            (p.says, p.act)
        };
        let is = |says: &str, act: Option<&str>| (says.to_owned(), act.map(str::to_owned));
        assert_eq!(said(PurchaseState::There, None, None), is("", Some("Get")));
        assert_eq!(said(PurchaseState::Waiting, None, None), is("On its way", None));
        let later = said(PurchaseState::Waiting, Some("the disk is full"), Some(10 * 60_000));
        assert_eq!(later, is("Not yet: the disk is full. chorus tries again in 10 min.", None));
        assert_eq!(
            said(PurchaseState::Failed, Some("it is gone"), None),
            is("It didn’t come: it is gone", Some("Try again"))
        );
        assert_eq!(said(PurchaseState::Done, None, None), is("In your library", Some("Get again")));
    }

    #[test]
    fn the_account_says_what_is_left_and_why_nothing_comes() {
        let all = [PurchaseState::There, PurchaseState::Failed, PurchaseState::Done];
        let some = shown(mine(all.map(|s| bought(s, None, None)).to_vec()), 0);
        assert_eq!((some.left, some.busy, some.trouble), (2, false, None));
        assert!(shown(mine(vec![bought(PurchaseState::Waiting, None, None)]), 0).busy);
        assert!(shown(BandcampDto { looked_at: None, ..mine(Vec::new()) }, 0).busy, "its list is being read");
        let ended = shown(BandcampDto { failure: Some("you signed out there".into()), ..mine(Vec::new()) }, 0);
        let says = "Nothing comes from Bandcamp now: you signed out there. Connect it again on the web.";
        assert_eq!(ended.trouble.as_deref(), Some(says));
    }
}
