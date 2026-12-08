//! The documents the search index is built from (chorus-search), read in one pass.
//!
//! **Flat reads, joined in Rust.** Each table is read once, whole, in its primary-key order (a
//! straight B-tree walk), and grouped by owner here. The first version used four correlated
//! `group_concat` subqueries per track: 805 ms at 100k tracks, against about a quarter of that
//! for flat reads (docs/design/PERF.md § "In-memory search").
//!
//! Importance signals are computed here too (meanings: chorus-search `Signals`): `library_depth`
//! (recordings crediting the first artist) and `footprint` (releases per recording, tracks per
//! release, releases per artist).

use std::collections::HashMap;

use chorus_search::{Doc, Field, Library, Signals};

use crate::{Result, Store};

/// Names of one owner, primary first (the order the tables give within an owner is by text).
type Names = HashMap<i64, Vec<String>>;

/// Group `(owner, text, is_primary)` rows, rows of one owner adjacent, into names with the
/// primary spelling first.
fn names(rows: impl IntoIterator<Item = (i64, String, bool)>) -> Names {
    let mut out: Names = HashMap::new();
    for (owner, text, primary) in rows {
        let v = out.entry(owner).or_default();
        if primary { v.insert(0, text) } else { v.push(text) }
    }
    out
}

/// One owner's credit, in position order: the names as credited and the artists.
#[derive(Default)]
struct Credit {
    names: Vec<String>,
    artists: Vec<i64>,
}

impl Credit {
    fn first(&self) -> Option<i64> {
        self.artists.first().copied()
    }
}

/// Group `(owner, artist, credited_as)` rows, in `(owner, position)` order, into credits.
fn credits(rows: impl IntoIterator<Item = (i64, i64, String)>) -> HashMap<i64, Credit> {
    let mut out: HashMap<i64, Credit> = HashMap::new();
    for (owner, artist, name) in rows {
        let c = out.entry(owner).or_default();
        c.artists.push(artist);
        c.names.push(name);
    }
    out
}

fn push_all(out: &mut Vec<(Field, String)>, field: Field, texts: Option<&Vec<String>>) {
    out.extend(texts.into_iter().flatten().map(|t| (field, t.clone())));
}

/// The name and credit tables, each read whole and grouped by owner.
struct NameTables {
    artist_names: Names,
    release_names: Names,
    recording_names: Names,
    release_credits: HashMap<i64, Credit>,
    recording_credits: HashMap<i64, Credit>,
}

impl Store {
    async fn name_tables(&self) -> Result<NameTables> {
        let db = self.reader();
        let artist_names = names(
            sqlx::query!(r#"SELECT artist_id AS "o!: i64", text, is_primary AS "p!: bool" FROM artist_alias"#)
                .fetch_all(db)
                .await?
                .into_iter()
                .map(|r| (r.o, r.text, r.p)),
        );
        let release_names = names(
            sqlx::query!(r#"SELECT release_id AS "o!: i64", text, is_primary AS "p!: bool" FROM release_alias"#)
                .fetch_all(db)
                .await?
                .into_iter()
                .map(|r| (r.o, r.text, r.p)),
        );
        let recording_names = names(
            sqlx::query!(r#"SELECT recording_id AS "o!: i64", text, is_primary AS "p!: bool" FROM recording_alias"#)
                .fetch_all(db)
                .await?
                .into_iter()
                .map(|r| (r.o, r.text, r.p)),
        );
        let release_credits = credits(
            sqlx::query!(
                r#"SELECT release_id AS "o!: i64", artist_id AS "a!: i64", credited_as FROM release_credit
                   ORDER BY release_id, position"#
            )
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|r| (r.o, r.a, r.credited_as)),
        );
        let recording_credits = credits(
            sqlx::query!(
                r#"SELECT recording_id AS "o!: i64", artist_id AS "a!: i64", credited_as FROM recording_credit
                   ORDER BY recording_id, position"#
            )
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|r| (r.o, r.a, r.credited_as)),
        );

        Ok(NameTables { artist_names, release_names, recording_names, release_credits, recording_credits })
    }

    /// Every artist, album and track as a search document (chorus-search builds its index from
    /// this). At 100k tracks this is one read of each library table; see docs/design/SEARCH.md.
    pub async fn search_library(&self) -> Result<Library> {
        let db = self.reader();
        let NameTables { artist_names, release_names, recording_names, release_credits, recording_credits } =
            self.name_tables().await?;

        // library_depth: the recordings crediting each artist, at any position.
        let mut depth: HashMap<i64, u32> = HashMap::new();
        for c in recording_credits.values() {
            for a in &c.artists {
                *depth.entry(*a).or_default() += 1;
            }
        }
        let depth_of = |artist: Option<i64>| artist.and_then(|a| depth.get(&a).copied()).unwrap_or(0);

        let track_rows = sqlx::query!(
            r#"SELECT t.id AS "id!: i64", t.release_id AS "rel!: i64", t.recording_id AS "rec!: i64",
                      rec.created_at AS "added!: i64"
               FROM track t JOIN recording rec ON rec.id = t.recording_id ORDER BY t.id"#
        )
        .fetch_all(db)
        .await?;

        // Footprints: releases per recording, tracks per release, releases per artist.
        let mut releases_of_recording: HashMap<i64, u32> = HashMap::new();
        let mut tracks_of_release: HashMap<i64, u32> = HashMap::new();
        for t in &track_rows {
            *releases_of_recording.entry(t.rec).or_default() += 1;
            *tracks_of_release.entry(t.rel).or_default() += 1;
        }
        let mut releases_of_artist: HashMap<i64, u32> = HashMap::new();
        for c in release_credits.values() {
            for a in &c.artists {
                *releases_of_artist.entry(*a).or_default() += 1;
            }
        }
        let count = |m: &HashMap<i64, u32>, k: i64| m.get(&k).copied().unwrap_or(0);

        // Artists: those credited on a release (the same set the artist list shows).
        let artists = sqlx::query!(r#"SELECT id AS "id!: i64", created_at FROM artist ORDER BY id"#)
            .fetch_all(db)
            .await?
            .into_iter()
            .filter(|r| releases_of_artist.contains_key(&r.id))
            .map(|r| {
                let mut fields = Vec::new();
                push_all(&mut fields, Field::Name, artist_names.get(&r.id));
                let signals = Signals {
                    library_depth: depth_of(Some(r.id)),
                    added_ms: r.created_at,
                    footprint: count(&releases_of_artist, r.id),
                };
                Doc { id: r.id, fields, signals }
            })
            .collect();

        let albums = sqlx::query!(r#"SELECT id AS "id!: i64", created_at FROM release ORDER BY id"#)
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|r| {
                let credit = release_credits.get(&r.id);
                let mut fields = Vec::new();
                push_all(&mut fields, Field::Name, release_names.get(&r.id));
                push_all(&mut fields, Field::Credit, credit.map(|c| &c.names));
                let signals = Signals {
                    library_depth: depth_of(credit.and_then(Credit::first)),
                    added_ms: r.created_at,
                    footprint: count(&tracks_of_release, r.id),
                };
                Doc { id: r.id, fields, signals }
            })
            .collect();

        let tracks = track_rows
            .into_iter()
            .map(|r| {
                let credit = recording_credits.get(&r.rec);
                let mut fields = Vec::new();
                push_all(&mut fields, Field::Name, recording_names.get(&r.rec));
                push_all(&mut fields, Field::Credit, credit.map(|c| &c.names));
                push_all(&mut fields, Field::Album, release_names.get(&r.rel));
                let signals = Signals {
                    library_depth: depth_of(credit.and_then(Credit::first)),
                    added_ms: r.added,
                    footprint: count(&releases_of_recording, r.rec),
                };
                Doc { id: r.id, fields, signals }
            })
            .collect();

        Ok(Library { artists, albums, tracks })
    }

    /// The newest change to the *library* (artists, releases, recordings, and their files: a new
    /// track on a known recording and release is only an `assets` change), or 0. The search index
    /// is rebuilt when this moves: it catches writes from other processes too (`chorusd scan`
    /// run beside a server), which the in-process change notifier cannot see.
    pub async fn library_generation(&self) -> Result<i64> {
        // ORDER BY … DESC LIMIT 1 walks the primary key backwards and stops at the first library
        // change; MAX() with a WHERE would scan the whole log.
        Ok(sqlx::query_scalar!(
            r#"SELECT seq AS "seq!: i64" FROM change WHERE entity IN ('artist', 'release', 'recording', 'assets')
               ORDER BY seq DESC LIMIT 1"#
        )
        .fetch_optional(self.reader())
        .await?
        .unwrap_or(0))
    }
}
