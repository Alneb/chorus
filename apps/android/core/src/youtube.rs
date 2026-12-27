//! The YouTube account the server asks with when YouTube refuses it as a stranger (docs/design/DISCOVERY.md §4). An
//! administrator signs in on Google's own page in the app's browser, and the app hands on what that page left. Nobody
//! else uses that sign-in, so YouTube renews it for the server alone; one copied out of a browser soon ends.

use std::fmt::Write;
use std::sync::Arc;

use chorus_client_core::api::Admission;
use chorus_client_core::format::plural;
use chorus_wire::discover::YoutubeCookies;

use crate::app::Chorus;
use crate::live::{Live, unix_now};
use crate::views::Trouble;

/// Cookies a signed-in browser sends to YouTube, one of each kind (as `web/src/lib/cookies.ts`).
const SIGNED_IN: [&str; 4] = ["LOGIN_INFO", "SID", "__Secure-1PSID", "__Secure-3PSID"];
const YEAR_S: i64 = 365 * 24 * 3600;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct YoutubeAccount {
    /// This phone may manage the server. An administrator's may not until they let it, in the browser.
    pub allowed: bool,
    /// There is one, and YouTube still accepts it.
    pub works: bool,
    /// There was one, and YouTube signed it out.
    pub ended: bool,
    /// How it stands, in a line.
    pub says: String,
}

/// Whether a page's cookies are those of somebody signed in at YouTube. `LOGIN_INFO` comes last, with YouTube's own page.
#[uniffi::export]
pub fn signed_in_at_youtube(cookies: &str) -> bool {
    let has = |name: &str| pairs(cookies).any(|(n, v)| n == name && !v.is_empty());
    has(SIGNED_IN[0]) && SIGNED_IN[1..].iter().any(|n| has(n))
}

#[uniffi::export]
impl Chorus {
    /// `None` for who isn't an administrator, and where the server asks no streaming service.
    pub async fn youtube_account(self: Arc<Self>) -> Result<Option<YoutubeAccount>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            if !api.me().await.map_err(|e| Trouble::asking(&e))?.admin {
                return Ok(None);
            }
            let it = match api.admin_extractor().await {
                Ok(it) => it,
                Err(e) if e.admission() == Admission::HoldForCredentials => return Ok(Some(not_allowed())),
                Err(e) => return Err(Trouble::asking(&e)),
            };
            Ok(it.extractor.is_some().then(|| stands(it.youtube_cookies.as_ref())))
        })
        .await
    }

    /// Hand the server the sign-in whose `cookies` YouTube's page left in the app's browser. It is tried at once.
    pub async fn connect_youtube(self: Arc<Self>, cookies: String) -> Result<YoutubeAccount, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { connect(&live, &cookies).await }).await
    }

    pub async fn disconnect_youtube(self: Arc<Self>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            live.session.client.api().remove_youtube_cookies().await.map(|_| ()).map_err(|e| Trouble::asking(&e))
        })
        .await
    }
}

async fn connect(live: &Live, cookies: &str) -> Result<YoutubeAccount, Trouble> {
    let file = cookie_file(cookies, unix_now().0 / 1000);
    let it = live.session.client.api().upload_youtube_cookies(file).await.map_err(|e| Trouble::asking(&e))?;
    Ok(stands(it.youtube_cookies.as_ref()))
}

/// The person is an administrator, and this phone's key is not one's.
fn not_allowed() -> YoutubeAccount {
    let says = "This device may not manage the server yet".to_owned();
    YoutubeAccount { allowed: false, works: false, ended: false, says }
}

fn stands(cookies: Option<&YoutubeCookies>) -> YoutubeAccount {
    let (works, ended, says) = match cookies {
        None => (false, false, "Not signed in".to_owned()),
        Some(c) if !c.accepted => (false, true, "YouTube ended this sign-in. Sign in again.".to_owned()),
        Some(c) if c.used == 0 => (true, false, "Signed in, not tried yet".to_owned()),
        Some(c) if c.failed == 0 => (true, false, format!("Signed in. It worked {}.", plural(c.used as usize, "time"))),
        Some(c) => {
            (true, false, format!("Signed in. It worked {} of {} times.", c.used.saturating_sub(c.failed), c.used))
        }
    };
    YoutubeAccount { allowed: true, works, ended, says }
}

/// Name and value of each cookie of a `Cookie` header.
fn pairs(cookies: &str) -> impl Iterator<Item = (&str, &str)> {
    let clean = |s: &str| !s.contains(char::is_control);
    let split = cookies.split(';').filter_map(|c| c.trim().split_once('='));
    split.filter(move |(n, v)| !n.is_empty() && clean(n) && clean(v))
}

/// They as the cookies.txt the server takes.
fn cookie_file(cookies: &str, now_s: i64) -> String {
    let until = now_s + YEAR_S;
    pairs(cookies).fold(String::new(), |mut file, (name, value)| {
        let _ = writeln!(file, ".youtube.com\tTRUE\t/\tTRUE\t{until}\t{name}\t{value}");
        file
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_is_known_by_youtubes_own_cookie_and_googles() {
        assert!(signed_in_at_youtube("YSC=a; LOGIN_INFO=made=up; __Secure-3PSID=made-up"));
        assert!(!signed_in_at_youtube("YSC=a; VISITOR_INFO1_LIVE=b"), "a stranger has these too");
        assert!(!signed_in_at_youtube("SID=made-up"), "YouTube's own page is still to come");
        assert!(!signed_in_at_youtube("LOGIN_INFO=; SID=made-up"));
        assert!(!signed_in_at_youtube(""));
    }

    #[test]
    fn the_file_has_a_line_for_each_cookie() {
        let file = cookie_file("LOGIN_INFO=a=b;  SID=c; =d; e; bad=x\ty", 1_000);
        let line = |rest: &str| format!(".youtube.com\tTRUE\t/\tTRUE\t31537000\t{rest}\n");
        assert_eq!(file, line("LOGIN_INFO\ta=b") + &line("SID\tc"));
    }

    #[test]
    fn it_says_how_the_account_stands() {
        let c = |accepted, used, failed| -> YoutubeCookies {
            serde_json::from_value(
                serde_json::json!({"uploaded_at": 1, "accepted": accepted, "used": used, "failed": failed}),
            )
            .unwrap()
        };
        let said = |c: Option<YoutubeCookies>| stands(c.as_ref());
        assert_eq!((said(None).works, said(None).ended), (false, false));
        assert_eq!(said(Some(c(true, 1, 0))).says, "Signed in. It worked 1 time.");
        assert_eq!(said(Some(c(true, 5, 2))).says, "Signed in. It worked 3 of 5 times.");
        assert!(said(Some(c(false, 5, 2))).ended);
    }
}
