//! The folders imports made for every year and week, made one for each place the playlists came from
//! (web/src/lib/playlistFolders.ts). Only one's own folders and playlists, so a guest tidies theirs too.

use std::collections::HashMap;
use std::sync::Arc;

use chorus_domain::id::{PlaylistFolderUid, PlaylistUid};
use chorus_domain::playlist::FolderContents;
use chorus_wire::playlists::{FolderDto, PlaylistPatch, Within};

use crate::app::Chorus;
use crate::lists::changed;
use crate::live::Live;
use crate::views::Trouble;

/// What tidying does; nothing where every folder is sensible already.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Plan {
    /// Each playlist, and the names of the folders it goes into, the outermost first.
    moves: Vec<(PlaylistUid, Vec<String>)>,
    /// The folders this leaves without a use, the innermost first.
    gone: Vec<PlaylistFolderUid>,
}

#[uniffi::export]
impl Chorus {
    /// As many playlists tidying would move; `None` when there is nothing to tidy.
    pub fn folders_to_tidy(&self) -> Option<u32> {
        let plan = plan(&self.signed_in().ok()?);
        (!plan.gone.is_empty()).then(|| u32::try_from(plan.moves.len()).unwrap_or(u32::MAX))
    }

    /// Put the playlists of odd folders into sensible ones, and take the odd ones away. No playlist is lost.
    pub async fn tidy_folders(self: Arc<Self>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let done = tidy(&live, plan(&live)).await;
            changed(&live, None).await;
            done
        })
        .await
    }
}

fn plan(live: &Live) -> Plan {
    let shelf = live.shelf();
    let mine = shelf.library.playlists.iter().filter(|p| p.mine);
    tidying(&shelf.library.folders, mine.map(|p| (p.id, p.folder)))
}

async fn tidy(live: &Live, plan: Plan) -> Result<(), Trouble> {
    let api = live.session.client.api();
    let mut folders = live.shelf().library.folders.clone();
    for (list, to) in plan.moves {
        let within = folder_at(live, &mut folders, &to).await?.map_or(Within::Top, Within::Folder);
        let patch = PlaylistPatch { name: None, folder: Some(within), rules: None, pinned: None };
        api.patch_playlist(list, &patch).await.map_err(Trouble::of)?;
    }
    // Only the folders go: a playlist put in one meanwhile moves up.
    for id in plan.gone {
        api.delete_folder(id, FolderContents::Keep).await.map_err(Trouble::of)?;
    }
    Ok(())
}

/// The folder at this path, made where it isn't there; `None`: the top.
async fn folder_at(
    live: &Live,
    all: &mut Vec<FolderDto>,
    path: &[String],
) -> Result<Option<PlaylistFolderUid>, Trouble> {
    let mut at = None;
    for name in path {
        let there = all.iter().find(|f| f.parent == at && f.name == *name).map(|f| f.id);
        at = Some(if let Some(id) = there {
            id
        } else {
            let made = live.session.client.api().create_folder(name, at).await.map_err(Trouble::of)?;
            let id = made.id;
            all.push(made);
            id
        });
    }
    Ok(at)
}

/// The names of the folder and of those it is in, the outermost first.
fn path_to(folders: &[FolderDto], id: PlaylistFolderUid) -> Vec<String> {
    let mut path = Vec::new();
    let mut at = Some(id);
    while let Some(f) = at.and_then(|id| folders.iter().find(|f| f.id == id)) {
        path.insert(0, f.name.clone());
        // Never round and round, whatever the copy says.
        at = f.parent.filter(|_| path.len() < folders.len());
    }
    path
}

/// Where a playlist in the folder at this path belongs: the import's rule (`folders_of` in import.rs).
fn sensible(path: &[String]) -> Vec<String> {
    let kept: Vec<_> = path.iter().filter(|n| !n.eq_ignore_ascii_case("imports")).cloned().collect();
    let from_listenbrainz = kept.first().is_some_and(|n| n.to_lowercase().starts_with("listenbrainz"));
    if from_listenbrainz { vec!["ListenBrainz".to_owned()] } else { kept }
}

fn tidying(folders: &[FolderDto], lists: impl Iterator<Item = (PlaylistUid, Option<PlaylistFolderUid>)>) -> Plan {
    let paths = folders.iter().map(|f| (f.id, path_to(folders, f.id)));
    let odd: HashMap<_, _> = paths.filter(|(_, path)| sensible(path) != *path).collect();
    let mut gone: Vec<_> = folders.iter().map(|f| f.id).filter(|id| odd.contains_key(id)).collect();
    gone.sort_by_key(|id| std::cmp::Reverse(odd[id].len()));
    Plan { moves: lists.filter_map(|(list, at)| Some((list, sensible(odd.get(&at?)?)))).collect(), gone }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn id(n: u32) -> String {
        format!("00000000-0000-7000-8000-{n:012}")
    }

    fn folder(n: u32, name: &str, parent: Option<u32>) -> FolderDto {
        serde_json::from_value(json!({"id": id(n), "name": name, "parent": parent.map(id)})).unwrap()
    }

    fn planned(folders: &[FolderDto], lists: &[(u32, Option<u32>)]) -> Plan {
        let one = |(n, at): &(u32, Option<u32>)| (id(*n).parse().unwrap(), at.map(|a| id(a).parse().unwrap()));
        tidying(folders, lists.iter().map(one))
    }

    #[test]
    fn the_years_and_weeks_of_listenbrainz_are_one_folder_and_ones_own_stay() {
        let path = |names: &[&str]| sensible(&names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>()).join("/");
        assert_eq!(path(&["ListenBrainz_recommendations", "2026", "W26"]), "ListenBrainz");
        assert_eq!(path(&["Imports", "Spotify"]), "Spotify");
        assert_eq!(path(&["Imports"]), "");
        assert_eq!(path(&["Trips", "2024"]), "Trips/2024");
    }

    #[test]
    fn playlists_of_odd_folders_move_and_the_innermost_folders_go_first() {
        let folders = [
            folder(1, "ListenBrainz_recommendations", None),
            folder(2, "2026", Some(1)),
            folder(3, "W26", Some(2)),
            folder(4, "Trips", None),
        ];
        let plan = planned(&folders, &[(10, Some(3)), (11, Some(4)), (12, None)]);
        assert_eq!(plan.moves, [(id(10).parse().unwrap(), vec!["ListenBrainz".to_owned()])]);
        assert_eq!(plan.gone.iter().map(ToString::to_string).collect::<Vec<_>>(), [id(3), id(2), id(1)]);
    }

    #[test]
    fn sensible_folders_are_left_alone() {
        let folders = [folder(1, "ListenBrainz", None), folder(2, "Spotify", None)];
        assert_eq!(planned(&folders, &[(10, Some(1)), (11, Some(2))]), Plan::default());
    }
}
