//! The magazines' lists against a local mock server (never their sites): the site's wishes come first, a column's page
//! names its albums, and a refusal is said in words.

use crate::mock;

use axum::http::StatusCode;
use chorus_domain::review::Reviewer;
use chorus_providers::reviews::{Reader, said};
use mock::{Mock, ok};

const LIST: &str = r#"<rss><channel>
    <item><title>The Best Jazz on Bandcamp, November 2026</title><link>https://daily.bandcamp.com/best-jazz/nov</link>
      <pubDate>Tue, 24 Nov 2026 14:44:02 +0000</pubDate></item>
    <item><title>Rosetta, &#8220;Temporal Lapse&#8221;</title><link>https://daily.bandcamp.com/album-of-the-day/rosetta</link>
      <pubDate>Mon, 23 Nov 2026 14:44:02 +0000</pubDate></item></channel></rss>"#;
const COLUMN: &str = r#"<script>{"genre":"x","keywords":"Jazz","y":1}</script><div data-player-infos="[{&quot;band_name&quot;:
    &quot;Marc Ribot&quot;,&quot;title&quot;:&quot;Hurry Red Telephone&quot;},{&quot;title&quot;:&quot;Nobody&#39;s&quot;}]"></div>"#;

#[tokio::test]
async fn a_list_and_its_columns_are_read_after_the_sites_wishes() {
    let m = Mock::start(|s| match s.path.as_str() {
        "/robots.txt" => ok("User-agent: *\nDisallow: /api/"),
        "/feed" => ok(LIST),
        "/best-jazz/nov" => ok(COLUMN),
        _ => (StatusCode::NOT_FOUND, Vec::new(), String::new()),
    })
    .await;
    let site = Reader::open(Reviewer::BandcampDaily, &m.base).await.unwrap();
    let list = site.list().await.unwrap();
    assert_eq!(list.reviews.iter().map(|r| r.album.as_str()).collect::<Vec<_>>(), ["Temporal Lapse"]);
    let albums = site.column(&list.columns[0]).await.unwrap();
    let named: Vec<_> = albums.iter().map(|r| (r.artist.as_str(), r.album.as_str(), r.genre.as_deref())).collect();
    assert_eq!(named, [("Marc Ribot", "Hurry Red Telephone", Some("Jazz"))]);
    let seen = m.seen();
    assert_eq!(seen.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(), ["/robots.txt", "/feed", "/best-jazz/nov"]);
    let agent = seen[1].header("user-agent").unwrap();
    assert!(agent.starts_with("chorus/") && seen[1].query.is_empty(), "nothing about anybody: {agent}");
}

#[tokio::test]
async fn a_site_that_closes_its_list_is_not_read_and_failures_are_said() {
    let of = Reviewer::Quietus;
    let closed = Mock::start(|_| ok("User-agent: *\nDisallow: /feed")).await;
    let e = Reader::open(of, &closed.base).await.unwrap().list().await.unwrap_err();
    assert_eq!(said(of, &e), "The Quietus asks programs not to read its list");
    assert_eq!(closed.seen().len(), 1);

    let broken = Mock::start(|s| match s.path.as_str() {
        "/robots.txt" => (StatusCode::NOT_FOUND, Vec::new(), String::new()),
        _ => (StatusCode::BAD_GATEWAY, Vec::new(), String::new()),
    })
    .await;
    let e = Reader::open(of, &broken.base).await.unwrap().list().await.unwrap_err();
    assert_eq!(said(of, &e), "The Quietus answered with error 502");

    let page = Mock::start(|_| ok("<!DOCTYPE html><title>Hello</title>")).await;
    let e = Reader::open(of, &page.base).await.unwrap().list().await.unwrap_err();
    assert_eq!(said(of, &e), "The Quietus's list of reviews can't be read");
    let away = Reader::open(of, "http://127.0.0.1:1").await.unwrap_err();
    assert_eq!(said(of, &away), "The Quietus doesn't answer");
}
