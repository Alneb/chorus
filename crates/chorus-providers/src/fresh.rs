//! What came out these days, from ListenBrainz (`GET /1/explore/fresh-releases/`, read 2026-12-22):
//! every release MusicBrainz has a date for, 111 in a day and 8,474 in 30 (3.7 MB), sent whole and
//! without an account. Nothing about anybody here is asked or told: who likes whom is compared here.
//! Over 60 days the answer passes 10 MB and may be a web page instead, so [`DAYS`] stays at a month.

use serde::Deserialize;

use crate::http::{self, Answer, ProviderError};

/// How far back is asked.
pub const DAYS: u32 = 30;
/// How far ahead: far fewer are announced (825 in 90 days, 360 KB, read 2026-12-24).
pub const DAYS_AHEAD: u32 = 90;
const SERVICE: &str = "ListenBrainz";

/// A release of these days.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FreshRelease {
    #[serde(rename = "release_name")]
    pub title: String,
    /// The credit as printed.
    #[serde(rename = "artist_credit_name")]
    pub artist: String,
    #[serde(default)]
    pub artist_mbids: Vec<String>,
    /// `2026-12-21`.
    pub release_date: Option<String>,
    pub release_group_mbid: Option<String>,
    /// "Album", "Single", "EP"…
    #[serde(rename = "release_group_primary_type")]
    pub kind: Option<String>,
    /// "Compilation", "Live", "DJ-mix"…
    #[serde(rename = "release_group_secondary_type")]
    pub second_kind: Option<String>,
}

fn decode(body: &str) -> Result<Vec<FreshRelease>, ProviderError> {
    #[derive(Deserialize)]
    struct Body {
        payload: Payload,
    }
    // Row by row: one that doesn't read leaves the others.
    #[derive(Deserialize)]
    struct Payload {
        releases: Vec<serde_json::Value>,
    }
    let body: Body = serde_json::from_str(body)
        .map_err(|e| ProviderError::transient(format!("{SERVICE}: unreadable list of new releases: {e}")))?;
    Ok(body.payload.releases.into_iter().filter_map(|r| serde_json::from_value(r).ok()).collect())
}

/// The releases of the last [`DAYS`] days, the newest first. `base`: [`crate::listenbrainz::DEFAULT_BASE_URL`].
pub async fn fresh_releases(base: &str) -> Result<Vec<FreshRelease>, ProviderError> {
    let mut found = ask(base, DAYS, false).await?;
    found.sort_by(|a, b| b.release_date.cmp(&a.release_date));
    Ok(found)
}

/// The releases announced for the next [`DAYS_AHEAD`] days, the soonest first; today's may be among them.
pub async fn coming_releases(base: &str) -> Result<Vec<FreshRelease>, ProviderError> {
    let mut found = ask(base, DAYS_AHEAD, true).await?;
    found.sort_by(|a, b| a.release_date.cmp(&b.release_date));
    Ok(found)
}

async fn ask(base: &str, days: u32, ahead: bool) -> Result<Vec<FreshRelease>, ProviderError> {
    let http = http::client_with_agent(&http::with_contact(None))?;
    let url = format!("{}/1/explore/fresh-releases/", base.trim_end_matches('/'));
    let (days, past, future) = (days.to_string(), (!ahead).to_string(), ahead.to_string());
    let asked = [("days", days.as_str()), ("past", &past), ("future", &future), ("sort", "release_date")];
    let resp = http.get(url).query(&asked).send().await.map_err(|e| ProviderError::from_transport(&e, SERVICE))?;
    let status = resp.status().as_u16();
    if (300..400).contains(&status) {
        return Err(http::redirected(SERVICE, status));
    }
    let good = resp.status().is_success();
    let body = http::read_body(resp, Answer::Catalogue, SERVICE).await?;
    if !good {
        let class = chorus_domain::retry::classify_http(status, http::now(), None);
        return Err(ProviderError::new(class, format!("{SERVICE} answered {status} for the new releases")));
    }
    decode(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_that_does_not_read_leaves_the_others_and_a_page_is_no_answer() {
        let body = r#"{"payload":{"total_count":3,"releases":[
            {"artist_credit_name":"Burial","artist_mbids":["9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6"],"release_date":"2026-12-21",
             "release_group_mbid":"d0a94cdb-58ed-43c7-80e9-5d252d5e032b","release_group_primary_type":"Single",
             "release_mbid":"5ed415cb-00d5-4a3c-8583-caf58a947606","release_name":"Dreamfear","release_tags":[]},
            {"artist_credit_name":null,"release_name":"Nobody's"},
            {"artist_credit_name":"Somebody","release_name":"Bare"}]}}"#;
        let all = decode(body).unwrap();
        assert_eq!(all.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Dreamfear", "Bare"]);
        assert_eq!((all[0].kind.as_deref(), all[0].second_kind.as_deref()), (Some("Single"), None));
        let e = decode("<!DOCTYPE html><title>Verifying your browser</title>").unwrap_err();
        assert!(e.class.retryable(), "{e}");
    }
}
