//! Writing into the library's files (`/api/tag-writes`) and moving them (`/api/moves`): each is previewed, done in
//! the background, and can be taken back.

use reqwest::Method;

use super::{Api, Failure};

impl Api {
    /// The newest tag writes (the library's values written into its files), previews left out.
    pub async fn tag_writes(&self) -> Result<Vec<chorus_wire::tag_writes::TagWriteDto>, Failure> {
        self.get("api/tag-writes").await
    }

    /// See what writing what the library says into these files would change; nothing is written.
    pub async fn preview_tag_write(
        &self,
        of: &chorus_wire::tag_writes::TagWriteIn,
    ) -> Result<chorus_wire::tag_writes::TagWriteDto, Failure> {
        self.send(Method::POST, "api/tag-writes", Some(of)).await
    }

    /// The folders right below `under` that have songs of the library in them; "": the top.
    pub async fn song_folders(&self, under: &str) -> Result<Vec<chorus_wire::tag_writes::SongFolderDto>, Failure> {
        self.with_query(Method::GET, "api/song-folders", &[("under", under.to_owned())], None::<&()>).await
    }

    /// What the files of these songs or albums hold in their own tags now.
    pub async fn file_tags(
        &self,
        of: &chorus_wire::tag_writes::FileTagsIn,
    ) -> Result<Vec<chorus_wire::tag_writes::FileTagsDto>, Failure> {
        self.send(Method::POST, "api/file-tags", Some(of)).await
    }

    /// One tag write and its files after `after` (the last page's `next`).
    pub async fn tag_write(
        &self,
        id: &str,
        after: Option<u32>,
    ) -> Result<chorus_wire::tag_writes::TagWritePage, Failure> {
        let after = after.map_or_else(String::new, |a| format!("?after={a}"));
        self.get(&format!("api/tag-writes/{id}{after}")).await
    }

    /// Write a preview into the files, in the background.
    pub async fn apply_tag_write(
        &self,
        id: &str,
        seen: &chorus_wire::tag_writes::TagWriteApply,
    ) -> Result<chorus_wire::tag_writes::TagWriteDto, Failure> {
        self.send(Method::POST, &format!("api/tag-writes/{id}/apply"), Some(seen)).await
    }

    /// Take a tag write back, in the background.
    pub async fn undo_tag_write(&self, id: &str) -> Result<chorus_wire::tag_writes::TagWriteDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/tag-writes/{id}/undo"), None).await
    }

    /// Take a tag write back in some of its files, in the background.
    pub async fn undo_tag_write_files(
        &self,
        id: &str,
        files: &chorus_wire::tag_writes::TagWriteUndoFiles,
    ) -> Result<chorus_wire::tag_writes::TagWriteDto, Failure> {
        self.send(Method::POST, &format!("api/tag-writes/{id}/undo-files"), Some(files)).await
    }

    /// The newest file moves, previews left out.
    pub async fn moves(&self) -> Result<Vec<chorus_wire::moves::MoveDto>, Failure> {
        self.get("api/moves").await
    }

    /// The rules that say where files belong.
    pub async fn move_rules(&self) -> Result<chorus_wire::moves::MoveRules, Failure> {
        self.get("api/moves/rules").await
    }

    /// Whether rules can be read, and what is wrong where.
    pub async fn check_move_rules(
        &self,
        rules: &chorus_wire::moves::MoveRulesIn,
    ) -> Result<chorus_wire::moves::MoveRulesChecked, Failure> {
        self.send(Method::POST, "api/moves/rules/check", Some(rules)).await
    }

    /// See where the rules put files; nothing is moved.
    pub async fn preview_move(&self, of: &chorus_wire::moves::MoveIn) -> Result<chorus_wire::moves::MoveDto, Failure> {
        self.send(Method::POST, "api/moves", Some(of)).await
    }

    /// One move and its files after `after` (the last page's `next`), in one state or any.
    pub async fn file_move(
        &self,
        id: &str,
        state: Option<chorus_domain::library_op::ItemState>,
        after: Option<u32>,
    ) -> Result<chorus_wire::moves::MovePage, Failure> {
        let state = state.map_or_else(String::new, |s| format!("&state={s}"));
        let after = after.map_or_else(String::new, |a| format!("&after={a}"));
        self.get(&format!("api/moves/{id}?{}", format!("{state}{after}").trim_start_matches('&'))).await
    }

    /// Do a previewed move, in the background.
    pub async fn apply_move(
        &self,
        id: &str,
        seen: &chorus_wire::moves::MoveApply,
    ) -> Result<chorus_wire::moves::MoveDto, Failure> {
        self.send(Method::POST, &format!("api/moves/{id}/apply"), Some(seen)).await
    }

    /// Put back what a move moved, in the background.
    pub async fn undo_move(&self, id: &str) -> Result<chorus_wire::moves::MoveDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/moves/{id}/undo"), None).await
    }
}
