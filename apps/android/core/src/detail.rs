//! Everything about one song: its facts, who made it, the albums it is on, its copies (and which one plays), and
//! the other versions the stream providers have.

use std::sync::Arc;

use chorus_client_core::details::{self, Fact, SongPage, song_page};
use chorus_domain::id::RecordingUid;
use chorus_wire::catalog::OtherVersion;

use crate::app::{Chorus, recording};
use crate::beyond::{Listed, offered};
use crate::live::Live;
use crate::shelf::{Shelf, capital};
use crate::views::{Place, Song, Trouble};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Told {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SongCopy {
    pub id: String,
    /// "FLAC · 16-bit · 44.1 kHz".
    pub name: String,
    pub facts: Vec<Told>,
    /// The person chose it.
    pub chosen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Appears {
    pub place: Place,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Details {
    pub title: String,
    pub artist: String,
    pub facts: Vec<Told>,
    pub credits: Vec<Told>,
    pub copies: Vec<SongCopy>,
    pub albums: Vec<Appears>,
    /// "Live version of", before the name of `song`.
    pub version_of: String,
    /// The song this is a version of.
    pub song: Option<Song>,
    /// Its other versions here.
    pub versions: Vec<Song>,
}

#[uniffi::export]
impl Chorus {
    /// From this phone's copy of the library, so without the server too.
    pub async fn details(self: Arc<Self>, song: String) -> Result<Details, Trouble> {
        let (live, id) = self.recorded(&song)?;
        self.on_core(async move {
            song_page(live.session.client.reads(), id).await.map(|p| of(&live.shelf(), p)).map_err(Trouble::of)
        })
        .await
    }

    /// Play this copy of a song from now on; `None`: the best one, as chorus sees it.
    pub async fn choose_copy(self: Arc<Self>, song: String, copy: Option<String>) -> Result<Details, Trouble> {
        let (live, id) = self.recorded(&song)?;
        let copy = copy.map(|c| c.parse()).transpose().map_err(Trouble::of)?;
        self.on_core(async move {
            details::pin_copy(&live.session.client, id, None, copy)
                .await
                .map(|p| of(&live.shelf(), p))
                .map_err(Trouble::of)
        })
        .await
    }

    /// Other versions of a song at the stream providers: live, remixed, covered.
    pub async fn versions(self: Arc<Self>, song: String) -> Result<Vec<Listed>, Trouble> {
        let (live, id) = self.recorded(&song)?;
        self.on_core(async move {
            let list = live.session.client.api().recording_versions(id).await.map_err(Trouble::of)?;
            Ok(list.versions.iter().filter_map(offered).collect())
        })
        .await
    }
}

impl Chorus {
    fn recorded(&self, song: &str) -> Result<(Live, RecordingUid), Trouble> {
        let live = self.signed_in()?;
        let track = song.parse().map_err(Trouble::of)?;
        let id = recording(&live, track).ok_or_else(|| Trouble::of("This song isn't known here yet."))?;
        Ok((live, id))
    }
}

fn of(shelf: &Shelf, p: SongPage) -> Details {
    let here = |v: &OtherVersion| shelf.song(v.track?);
    let version = p.version.as_deref().unwrap_or("another");
    let told = |facts: Vec<Fact>| -> Vec<Told> {
        facts.into_iter().map(|f| Told { label: f.label, value: f.value }).collect()
    };
    Details {
        version_of: format!("{} version of", capital(version)),
        song: p.versions.iter().find(|v| v.is_song).and_then(here),
        versions: p.versions.iter().filter(|v| !v.is_song).filter_map(here).collect(),
        title: p.title,
        artist: p.credit,
        facts: told(p.facts),
        credits: told(p.credits),
        copies: p
            .copies
            .into_iter()
            .map(|c| SongCopy { id: c.id.to_string(), name: c.label, facts: told(c.facts), chosen: c.pinned })
            .collect(),
        albums: p
            .appearances
            .into_iter()
            .map(|a| Appears { place: Place::Album { id: a.group.to_string() }, name: a.label })
            .collect(),
    }
}
