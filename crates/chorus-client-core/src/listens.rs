//! Library search and the listen history routes (`/api/search`, `/api/listens/*`) as typed
//! [`Api`] calls: one's listens, deleting one, and fixing which recording a scrobbled text is
//! linked to (design/SCROBBLES.md §Links).

use chorus_domain::id::{ListenId, RecordingUid};
use chorus_wire::library::SearchResult;
use chorus_wire::likes::ListenDeleted;
use chorus_wire::links::{LinkIn, LinkOut, ResolveOut, SuspectDto, UnlinkedPage};
use chorus_wire::plays::ListenDto;
use reqwest::Method;

use crate::api::{Api, Failure};

impl Api {
    /// Search artists, albums and tracks at once (prefixes of names and titles); `limit` per kind.
    pub async fn search(&self, q: &str, limit: Option<u32>) -> Result<SearchResult, Failure> {
        let mut query = vec![("q", q.to_owned())];
        query.extend(limit.map(|l| ("limit", l.to_string())));
        self.with_query::<(), _>(Method::GET, "api/search", &query, None).await
    }

    /// One's listens, newest first; the next page is `before` the last one's `at`.
    pub async fn listens(&self, before: Option<i64>, limit: Option<u32>) -> Result<Vec<ListenDto>, Failure> {
        let mut query = Vec::new();
        query.extend(before.map(|b| ("before", b.to_string())));
        query.extend(limit.map(|l| ("limit", l.to_string())));
        self.with_query::<(), _>(Method::GET, "api/listens", &query, None).await
    }

    /// Delete one of one's listens (and ask the services that have it to delete it too).
    pub async fn delete_listen(&self, id: ListenId) -> Result<ListenDeleted, Failure> {
        self.send::<(), _>(Method::DELETE, &format!("api/listens/{}", id.raw()), None).await
    }

    /// One's scrobbled texts linked to no recording, most listened first.
    pub async fn unlinked(&self, limit: Option<u32>, offset: Option<u32>) -> Result<UnlinkedPage, Failure> {
        let mut query = Vec::new();
        query.extend(limit.map(|l| ("limit", l.to_string())));
        query.extend(offset.map(|o| ("offset", o.to_string())));
        self.with_query::<(), _>(Method::GET, "api/listens/unlinked", &query, None).await
    }

    /// Automatic links whose text doesn't read like their recording (scoring `below`), worst first.
    pub async fn suspicious(&self, below: Option<f64>, limit: Option<u32>) -> Result<Vec<SuspectDto>, Failure> {
        let mut query = Vec::new();
        query.extend(below.map(|b| ("below", b.to_string())));
        query.extend(limit.map(|l| ("limit", l.to_string())));
        self.with_query::<(), _>(Method::GET, "api/listens/suspicious", &query, None).await
    }

    /// Link a text (its key) to a recording by hand.
    pub async fn link_text(&self, key: &str, recording: RecordingUid) -> Result<LinkOut, Failure> {
        self.send(Method::PUT, &format!("api/listens/links/{key}"), Some(&LinkIn { recording })).await
    }

    /// Remove a text's link; `keep` (the server's default) stops the resolver linking it again.
    pub async fn unlink_text(&self, key: &str, keep: Option<bool>) -> Result<LinkOut, Failure> {
        let query: Vec<_> = keep.map(|k| ("keep", k.to_string())).into_iter().collect();
        self.with_query::<(), _>(Method::DELETE, &format!("api/listens/links/{key}"), &query, None).await
    }

    /// Run the library resolver over one's unlinked texts now (and MusicBrainz, when on).
    pub async fn resolve_listens(&self) -> Result<ResolveOut, Failure> {
        self.send::<(), _>(Method::POST, "api/listens/resolve", None).await
    }
}
