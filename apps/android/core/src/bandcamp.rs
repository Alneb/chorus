//! The person's account at Bandcamp [G-219]. What they bought there stands in the library and streams; it is downloaded to the
//! server from the album's own menu, by those who may. They sign in on Bandcamp's own page, and the app hands on its cookie.

use std::sync::Arc;

use chorus_domain::id::ReleaseUid;
use chorus_wire::bandcamp::{BandcampDto, BandcampListsDto, PurchaseState, WishDto};

use crate::app::Chorus;
use crate::beyond::{About, To, here};
use crate::live::{Live, unix_now};
use crate::shelf::Shelf;
use crate::views::{Place, Trouble};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Bandcamp {
    /// Its name there.
    pub name: String,
    /// How far it is, in a line.
    pub says: String,
    /// What is bought from now on is downloaded to the server.
    pub automatic: bool,
    /// Why nothing new comes from there now, and what happens next.
    pub trouble: Option<String>,
    /// It has to be signed in again.
    pub ended: bool,
    /// Albums are on their way into the library: worth asking again soon.
    pub busy: bool,
    /// The albums in the library that stream from there: bought, and not downloaded.
    pub albums: Vec<String>,
    /// Those whose download failed.
    pub failed: Vec<Purchase>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Purchase {
    /// What `fetch_purchase` takes.
    pub id: String,
    pub title: String,
    pub why: String,
}

/// What is bought there and stands in the library, what is wished for and isn't bought, and what those one follows put out.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ShopAlbums {
    pub bought: Vec<ShopAlbum>,
    pub wished: Vec<ShopAlbum>,
    pub news: Vec<ShopAlbum>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShopAlbum {
    pub title: String,
    pub by: String,
    pub cover: Option<String>,
    /// `None`: a song alone, which only `page` shows.
    pub to: Option<To>,
    /// Its page at Bandcamp; empty for what is here.
    pub page: String,
}

/// Whether a page's cookies hold Bandcamp's sign-in.
#[uniffi::export]
pub fn signed_in_at_bandcamp(cookies: &str) -> bool {
    cookies.split(';').any(|c| c.trim().strip_prefix("identity=").is_some_and(|v| v.len() >= 16))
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

    /// Empty when no account is connected.
    pub async fn bandcamp_albums(self: Arc<Self>) -> Result<ShopAlbums, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let mine = match api.bandcamp().await {
                Ok(mine) => mine,
                Err(e) if e.is_not_found() => return Ok(ShopAlbums::default()),
                Err(e) => return Err(Trouble::asking(&e)),
            };
            let lists = api.bandcamp_lists().await.map_err(|e| Trouble::asking(&e))?;
            Ok(albums(&live.shelf(), mine, lists))
        })
        .await
    }

    /// What the artist wrote about an album of the library, and whom they credit; `None` where nothing is at Bandcamp.
    pub async fn bandcamp_notes(self: Arc<Self>, album: String) -> Result<Option<About>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let id = album.parse().map_err(Trouble::of)?;
            let Some(edition) = live.shelf().library.album(id).and_then(|a| a.edition) else { return Ok(None) };
            notes(&live, &format!("chorus:{edition}")).await
        })
        .await
    }

    /// [`Self::bandcamp_notes`] of an album the library doesn't have, by its [`crate::beyond::Far::at`].
    pub async fn bandcamp_notes_far(self: Arc<Self>, at: String) -> Result<Option<About>, Trouble> {
        let live = self.signed_in()?;
        if !at.starts_with("bandcamp:") {
            return Ok(None);
        }
        self.on_core(async move { notes(&live, &at).await }).await
    }

    /// Connect the account whose `cookies` Bandcamp's page left in the app's browser.
    pub async fn connect_bandcamp(self: Arc<Self>, cookies: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            live.session.client.api().connect_bandcamp(cookies).await.map(|_| ()).map_err(|e| Trouble::asking(&e))
        })
        .await
    }

    pub async fn disconnect_bandcamp(self: Arc<Self>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(
            async move { live.session.client.api().disconnect_bandcamp().await.map_err(|e| Trouble::asking(&e)) },
        )
        .await
    }

    /// Whether what is bought from now on is downloaded to the server.
    pub async fn set_bandcamp(self: Arc<Self>, automatic: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            live.session.client.api().set_bandcamp(automatic).await.map(|_| ()).map_err(|e| Trouble::asking(&e))
        })
        .await
    }

    /// Try the download of a purchase again.
    pub async fn fetch_purchase(self: Arc<Self>, id: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            live.session.client.api().fetch_purchases(Some(vec![id])).await.map(|_| ()).map_err(|e| Trouble::asking(&e))
        })
        .await
    }
}

async fn notes(live: &Live, at: &str) -> Result<Option<About>, Trouble> {
    let said = live.session.client.api().bandcamp_notes(at).await.map_err(|e| Trouble::asking(&e))?;
    let text = [said.about, said.credits].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
    Ok((!text.is_empty()).then(|| About {
        text,
        from: "Bandcamp".to_owned(),
        page: said.page,
        links: Vec::new(),
        discogs: None,
        ties: Vec::new(),
        series: Vec::new(),
    }))
}

fn albums(shelf: &Shelf, mine: BandcampDto, lists: BandcampListsDto) -> ShopAlbums {
    let place = |edition: ReleaseUid| here(shelf, edition).map(|place: Place| To::Here { place });
    let has: Vec<ReleaseUid> = mine.purchases.iter().filter_map(|p| p.album).collect();
    let bought = mine.purchases.into_iter().filter_map(|p| {
        let edition = p.album?;
        let to = Some(place(edition)?);
        Some(ShopAlbum { title: p.title, by: p.artist, cover: Some(edition.to_string()), to, page: String::new() })
    });
    let shown = |w: WishDto| ShopAlbum {
        to: w.ours.and_then(place).or(w.at.map(|at| To::Album { at })),
        cover: w.ours.map(|edition| edition.to_string()).or(w.cover_url),
        title: w.title,
        by: w.artist,
        page: w.url,
    };
    let wished = lists.wishes.into_iter().filter(|w| w.ours.is_none_or(|edition| !has.contains(&edition)));
    ShopAlbums {
        bought: bought.collect(),
        wished: wished.map(shown).collect(),
        news: lists.news.into_iter().map(shown).collect(),
    }
}

/// The words are the web's (`settings/Bandcamp.svelte`).
fn shown(mine: BandcampDto, now: i64) -> Bandcamp {
    let bought = mine.purchases.len();
    let bought = if bought == 1 { "1 purchase".to_owned() } else { format!("{bought} purchases") };
    let streams = mine.purchases.iter().filter(|p| p.state != PurchaseState::Done);
    let albums = streams.filter_map(|p| p.album.as_ref().map(ToString::to_string)).collect();
    let failed = mine.purchases.into_iter().filter(|p| p.state == PurchaseState::Failed);
    Bandcamp {
        says: match (mine.looked_at, mine.to_come) {
            (None, _) => "Reading what you bought…".to_owned(),
            (_, 0) => format!("{bought} in your library"),
            (_, n) => format!("{bought}; {n} still on the way into your library"),
        },
        busy: mine.failure.is_none() && (mine.looked_at.is_none() || mine.to_come > 0),
        ended: mine.failure.is_some() && mine.next_look_at.is_none(),
        trouble: mine.failure.map(|why| {
            let next = mine.next_look_at.map(|at| again(at, now)).unwrap_or_default();
            format!("Nothing new comes from Bandcamp now: {why}.{next}")
        }),
        name: mine.name,
        automatic: mine.automatic,
        albums,
        failed: failed
            .map(|p| Purchase {
                id: p.id,
                title: if p.title.is_empty() { "A purchase without a name".to_owned() } else { p.title },
                why: p.reason.unwrap_or_default(),
            })
            .collect(),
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
    use chorus_wire::bandcamp::PurchaseDto;

    use super::*;

    fn bought(state: PurchaseState, reason: Option<&str>) -> PurchaseDto {
        PurchaseDto {
            id: "p1".into(),
            artist: "Somebody".into(),
            title: String::new(),
            album: None,
            cover_url: None,
            state,
            reason: reason.map(Into::into),
            next_try_at: None,
        }
    }

    fn mine(purchases: Vec<PurchaseDto>) -> BandcampDto {
        BandcampDto {
            name: "somebody".into(),
            automatic: false,
            looked_at: Some(1),
            next_look_at: Some(10 * 60_000),
            failure: None,
            to_come: 0,
            purchases,
        }
    }

    #[test]
    fn the_account_says_how_far_it_is() {
        let two = || vec![bought(PurchaseState::There, None), bought(PurchaseState::Failed, Some("it is gone"))];
        let some = shown(mine(two()), 0);
        assert_eq!((some.says.as_str(), some.busy, some.ended), ("2 purchases in your library", false, false));
        assert_eq!(some.failed.iter().map(|p| p.why.as_str()).collect::<Vec<_>>(), ["it is gone"]);
        let coming = shown(BandcampDto { to_come: 1, ..mine(two()) }, 0);
        assert_eq!((coming.says.as_str(), coming.busy), ("2 purchases; 1 still on the way into your library", true));
        let read = shown(BandcampDto { looked_at: None, ..mine(Vec::new()) }, 0);
        assert_eq!((read.says.as_str(), read.busy), ("Reading what you bought…", true));
    }

    #[test]
    fn only_what_still_streams_is_marked_as_from_there() {
        let [streams, here] = ["0190f3a4-7b2c-7d3e-8f40-123456789abc", "0190f3a4-7b2c-7d3e-8f40-123456789abd"];
        let at = |album: &str, state| PurchaseDto { album: Some(album.parse().unwrap()), ..bought(state, None) };
        let all =
            [at(streams, PurchaseState::There), at(here, PurchaseState::Done), bought(PurchaseState::There, None)];
        assert_eq!(shown(mine(all.into()), 0).albums, [streams]);
    }

    #[test]
    fn it_says_why_nothing_comes_and_what_happens_next() {
        let failed = || BandcampDto { failure: Some("it doesn't answer".into()), ..mine(Vec::new()) };
        let says = "Nothing new comes from Bandcamp now: it doesn't answer. chorus tries again in 10 min.";
        assert_eq!(shown(failed(), 0).trouble.as_deref(), Some(says));
        assert!(!shown(failed(), 0).ended);
        assert!(shown(BandcampDto { next_look_at: None, ..failed() }, 0).ended);
    }

    #[test]
    fn the_sign_in_is_known_among_the_cookies() {
        assert!(signed_in_at_bandcamp("client_id=9; identity=7%09abc-of-a-browser; js_logged_in=1"));
        assert!(!signed_in_at_bandcamp("client_id=9; js_logged_in=0"));
        assert!(!signed_in_at_bandcamp(""));
    }
}
