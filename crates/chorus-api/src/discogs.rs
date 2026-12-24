//! Pages of Discogs to read (docs/design/METADATA.md §9.4): an album with its editions, an artist, a label. Every
//! answer is asked for live and nothing is stored; 409 on a server without a Discogs token.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::scope::LibraryScope;
use chorus_domain::source::Source;
use chorus_services::metadata::MetadataError;
use chorus_wire::discogs::{DiscogsList, DiscogsPage};
use chorus_wire::info::InfoDto;
use serde::Deserialize;

use crate::extract::{Json, Path, Query};
use crate::metadata::metadata_err;
use crate::ports::DiscogsPages;
use crate::{ApiError, ApiState, Authed, ErrorBody};

const SITE: &str = "https://www.discogs.com/";

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListPage {
    /// From 1, the default.
    pub page: Option<u32>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchPage {
    /// The words to search for (1–300 characters).
    pub q: String,
    /// From 1, the default.
    pub page: Option<u32>,
}

fn discogs(state: &ApiState) -> Result<&dyn DiscogsPages, ApiError> {
    state.ports.discogs.as_deref().ok_or_else(|| metadata_err(MetadataError::Off(Source::Discogs)))
}

/// An album, an edition, an artist or a label at Discogs, asked for now.
#[utoipa::path(get, path = "/api/discogs/{kind}/{id}", tag = "discover", operation_id = "discogs_page",
    params(("kind" = String, Path, description = "`master` (an album), `release` (an edition), `artist` or `label`"),
        ("id" = u64, Path, description = "Discogs' own number")),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = DiscogsPage), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "this server has no Discogs token"),
        (status = 502, body = ErrorBody, description = "Discogs could not answer now")))]
pub async fn discogs_page(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path((kind, id)): Path<(String, u64)>,
) -> Result<Json<DiscogsPage>, ApiError> {
    let found = discogs(&state)?.page(&kind, id).await.map_err(metadata_err)?;
    found.map(Json).ok_or(ApiError::NotFound("page"))
}

/// An album's editions, or the records of an artist or a label, the oldest first.
#[utoipa::path(get, path = "/api/discogs/{kind}/{id}/list", tag = "discover", operation_id = "discogs_list",
    params(("kind" = String, Path, description = "`master`, `artist` or `label`"),
        ("id" = u64, Path, description = "Discogs' own number"), ListPage),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = DiscogsList), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "this server has no Discogs token"),
        (status = 502, body = ErrorBody, description = "Discogs could not answer now")))]
pub async fn discogs_list(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Path((kind, id)): Path<(String, u64)>,
    Query(p): Query<ListPage>,
) -> Result<Json<DiscogsList>, ApiError> {
    let found = discogs(&state)?.list(&kind, id, p.page.unwrap_or(1)).await.map_err(metadata_err)?;
    found.map(Json).ok_or(ApiError::NotFound("page"))
}

/// Albums, editions, artists and labels at Discogs that these words find.
#[utoipa::path(get, path = "/api/discogs/search", tag = "discover", operation_id = "discogs_search",
    params(SearchPage),
    security(("device_key" = ["library"]), ("session" = [])),
    responses((status = 200, body = DiscogsList), (status = 400, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "this server has no Discogs token"),
        (status = 502, body = ErrorBody, description = "Discogs could not answer now")))]
pub async fn discogs_search(
    _auth: Authed<LibraryScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<SearchPage>,
) -> Result<Json<DiscogsList>, ApiError> {
    let words = p.q.trim();
    if words.is_empty() || words.chars().count() > 300 {
        return Err(ApiError::BadRequest("search for 1 to 300 characters"));
    }
    Ok(Json(discogs(&state)?.search(words, p.page.unwrap_or(1)).await.map_err(metadata_err)?))
}

/// Where Discogs has what `info` is about, when this server can show it.
pub(crate) fn led_to_discogs(state: &ApiState, info: InfoDto) -> InfoDto {
    let known = info.links.iter().find_map(|l| page_at(&l.url));
    let discogs = state.ports.discogs.as_ref().map(|_| known.unwrap_or_else(|| "search".to_owned()));
    InfoDto { discogs, ..info }
}

/// `master/7` of `https://www.discogs.com/master/7-Harbour-Low-Water`.
fn page_at(url: &str) -> Option<String> {
    let (kind, id) = url.strip_prefix(SITE)?.split_once('/')?;
    let id: String = id.chars().take_while(char::is_ascii_digit).collect();
    let known = matches!(kind, "master" | "release" | "artist" | "label") && !id.is_empty();
    known.then(|| format!("{kind}/{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_names_its_page() {
        assert_eq!(page_at("https://www.discogs.com/master/7-Harbour-Low-Water").as_deref(), Some("master/7"));
        assert_eq!(page_at("https://www.discogs.com/artist/12").as_deref(), Some("artist/12"));
        assert_eq!(page_at("https://www.discogs.com/user/12"), None);
        assert_eq!(page_at("https://example.org/artist/12"), None);
    }
}
