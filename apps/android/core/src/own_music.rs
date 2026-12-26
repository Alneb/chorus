//! Music that is on the phone already, in a folder the person picked (docs/design/DEVICE-FILES.md). The reading and
//! the matching are [`chorus_client_core::own_files`]'s.

use std::path::PathBuf;

use crate::app::Chorus;
use crate::live::Live;
use crate::shelf::count;
use crate::views::{News, Trouble};

/// What the downloads page says of it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OwnMusic {
    pub folder: Option<String>,
    pub files: u32,
    /// How many of them are songs of the library, which play from here.
    pub known: u32,
    /// Those that aren't, and play from here alone.
    pub others: u32,
    pub nameless: u32,
    pub reading: bool,
    pub problem: Option<String>,
    /// Where downloads lie as plain files; none: only inside the app.
    pub downloads: Option<String>,
}

#[uniffi::export]
impl Chorus {
    pub fn own_music(&self) -> Option<OwnMusic> {
        let live = self.live()?;
        let view = live.session.own_files.view();
        let v = view.borrow();
        let text = |p: &PathBuf| p.to_string_lossy().into_owned();
        Some(OwnMusic {
            folder: v.folder.as_ref().map(text),
            files: count(v.files),
            known: count(v.known),
            others: count(v.others),
            nameless: count(v.nameless),
            reading: v.reading,
            problem: v.problem.clone(),
            downloads: self.music().as_ref().map(text),
        })
    }

    /// Play from this folder too; none: from no folder any more. Its files stay as they are.
    pub fn pick_own_music(&self, folder: Option<String>) -> Result<(), Trouble> {
        self.signed_in()?.session.own_files.pick(folder.map(PathBuf::from)).map_err(Trouble::of)
    }

    /// Read the folder again, now.
    pub fn look_at_own_music(&self) {
        if let Some(live) = self.live() {
            live.session.own_files.look();
        }
    }
}

/// Tell of every change.
pub(crate) async fn follow(live: Live) {
    let mut view = live.session.own_files.view();
    while view.changed().await.is_ok() {
        view.borrow_and_update();
        live.listener.news(News::OwnMusic);
    }
}
