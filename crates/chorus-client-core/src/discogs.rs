//! Discogs' pages, read live through the server (docs/design/METADATA.md §9.4). Online only: its terms let nobody
//! keep them.

use chorus_wire::discogs::{DiscogsList, DiscogsPage};
use reqwest::Method;

use crate::api::{Api, Failure};

impl Api {
    /// The page at `at`: `master/7`, `release/42`, `artist/1` or `label/3`.
    pub async fn discogs_page(&self, at: &str) -> Result<DiscogsPage, Failure> {
        self.get(&format!("api/discogs/{at}")).await
    }

    /// The editions or records under it, from page 1.
    pub async fn discogs_list(&self, at: &str, page: u32) -> Result<DiscogsList, Failure> {
        self.get(&format!("api/discogs/{at}/list?page={page}")).await
    }

    pub async fn discogs_search(&self, words: &str, page: u32) -> Result<DiscogsList, Failure> {
        let query = [("q", words.to_owned()), ("page", page.to_string())];
        self.with_query::<(), _>(Method::GET, "api/discogs/search", &query, None).await
    }
}
