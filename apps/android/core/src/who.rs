//! What the person may do on the server, and whether a release is newer than this app (docs/design/ANDROID.md).

use std::sync::Arc;

use crate::app::Chorus;
use crate::views::Trouble;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Who {
    /// The server's version, when this app is of an older one.
    pub newer: Option<String>,
    /// They may correct the library, for everybody: a guest never, a member only when an administrator lets them.
    pub corrects: bool,
    /// They may have files saved on the server; a guest never.
    pub adds: bool,
}

#[uniffi::export]
impl Chorus {
    /// The person may have files saved on the server; `false` until the server said so, and for a guest.
    pub fn adds(&self) -> bool {
        self.live().is_some_and(|live| live.shelf().coming.is_some())
    }

    /// `app`: the version of this app.
    pub async fn who(self: Arc<Self>, app: String) -> Result<Who, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let me = live.session.client.api().me().await.map_err(Trouble::of)?;
            // The server is there.
            let told = live.clone();
            tokio::spawn(async move { told.reports.send(&told).await });
            let newer = me.version.as_deref().and_then(|v| newer_than(v.to_owned(), app));
            Ok(Who { newer, corrects: me.curate, adds: me.adds || me.curate })
        })
        .await
    }
}

/// `version`, if both are releases and it is the later one.
#[uniffi::export]
pub fn newer_than(version: String, than: String) -> Option<String> {
    let (version, than) = (release(&version)?, release(&than)?);
    let [major, minor, patch] = version;
    (version > than).then(|| format!("{major}.{minor}.{patch}"))
}

fn release(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

#[cfg(test)]
mod tests {
    fn newer(version: &str, than: &str) -> Option<String> {
        super::newer_than(version.to_owned(), than.to_owned())
    }

    #[test]
    fn only_a_later_release_is_news() {
        assert_eq!(newer("0.0.26", "0.0.24").as_deref(), Some("0.0.26"));
        assert_eq!(newer("0.0.100", "0.0.99").as_deref(), Some("0.0.100"), "numbers, not letters");
        assert_eq!(newer("0.1.0", "0.0.30").as_deref(), Some("0.1.0"));
        assert_eq!(newer("1.0.0", "0.0.30").as_deref(), Some("1.0.0"));
        for (server, app) in
            [("0.0.25", "0.0.25"), ("0.0.24", "0.0.25"), ("0.0.26-dev", "0.0.25"), ("../x", "0.0.1"), ("", "")]
        {
            assert_eq!(newer(server, app), None, "{server} and {app}");
        }
    }
}
