//! Everything about one song: its facts, who made it, the albums it is on, its copies (and which one plays), and
//! the other versions the stream providers have.

use std::sync::Arc;

use chorus_client_core::details::{self, CopyDetail, Fact, SongPage, song_page};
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

/// What each copy is called: several are told apart by the album each is from.
fn copy_names(p: &SongPage) -> Vec<String> {
    let name = |c: &CopyDetail| {
        let on = p.appearances.iter().find(|a| Some(a.edition) == c.edition);
        on.filter(|_| p.copies.len() > 1).map_or_else(|| c.label.clone(), |a| format!("{} · {}", c.label, a.label))
    };
    p.copies.iter().map(name).collect()
}

fn of(shelf: &Shelf, p: SongPage) -> Details {
    let here = |v: &OtherVersion| shelf.song(v.track?);
    let version = p.version.as_deref().unwrap_or("another");
    let told = |facts: Vec<Fact>| -> Vec<Told> {
        facts.into_iter().map(|f| Told { label: capital(&f.label), value: f.value }).collect()
    };
    let names = copy_names(&p);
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
            .zip(names)
            .map(|(c, name)| SongCopy { id: c.id.to_string(), name, facts: told(c.facts), chosen: c.pinned })
            .collect(),
        albums: p
            .appearances
            .into_iter()
            .map(|a| Appears { place: Place::Album { id: a.group.to_string() }, name: a.label })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use chorus_client_core::details::Appearance;
    use chorus_domain::id::Uid;

    use super::*;

    #[test]
    fn copies_of_one_format_are_told_apart_by_their_album() {
        let copy = |n: u128, edition: Option<u128>| CopyDetail {
            id: Uid::from_u128(n),
            track: None,
            pinned: false,
            edition: edition.map(Uid::from_u128),
            pinned_on_edition: false,
            label: "FLAC".into(),
            facts: Vec::new(),
        };
        let on = |n: u128, label: &str| Appearance {
            group: Uid::from_u128(n),
            edition: Uid::from_u128(n),
            label: label.into(),
        };
        let mut page = SongPage {
            id: Uid::from_u128(1),
            title: "Morning".into(),
            credit: "Someone".into(),
            facts: Vec::new(),
            credits: Vec::new(),
            copies: vec![copy(1, Some(1)), copy(2, Some(2)), copy(3, None)],
            appearances: vec![on(1, "Days · track 1"), on(2, "Best of · track 9")],
            version: None,
            versions: Vec::new(),
        };
        assert_eq!(copy_names(&page), ["FLAC · Days · track 1", "FLAC · Best of · track 9", "FLAC"]);
        page.copies.truncate(1);
        assert_eq!(copy_names(&page), ["FLAC"], "alone it needs no album");
    }
}
