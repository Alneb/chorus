//! The documents the search index is built from (chorus-search), read in one pass.
//!
//! **Whole tables, packed into one row.** Each large table is read once, whole, as a single
//! JSON array (`json_group_array(json_array(…))`), parsed with serde_json and grouped
//! by owner here. Why: sqlx costs about 1.8 µs per *row* (each value is copied with
//! `sqlite3_value_dup`, boxed, and sent over a channel from the connection's worker thread), so
//! 400k rows cost about 0.6 s, while SQLite builds the same data as one 3 MB row in about 25 ms.
//! The SQL is still checked against the schema at compile time; the tuple shapes are checked by
//! serde at run time and by the store tests. Measurements: docs/design/PERF.md § "In-memory search".
//!
//! Importance signals are computed here too (meanings: chorus-search `Signals`): `library_depth`
//! (recordings crediting the first artist) and `footprint` (releases per recording, tracks per
//! release, releases per artist).

use std::collections::{HashMap, HashSet};

use chorus_domain::time::UnixMs;
use chorus_search::{Doc, Field, Library, Signals};

use crate::{Result, Store, StoreError};

/// A packed alias row: (owner, text, is_primary).
type NameRow = (i64, String, u8);

/// Names of one owner, primary first.
type Names = HashMap<i64, Vec<String>>;

/// Group `(owner, text, is_primary)` rows, in any order, into names with the primary spelling
/// first.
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

/// Group `(owner, position, artist, credited_as)` rows, in any order, into credits in
/// position order.
fn credits(rows: Vec<(i64, u32, i64, String)>) -> HashMap<i64, Credit> {
    let mut by_owner: HashMap<i64, Vec<(u32, i64, String)>> = HashMap::new();
    for (owner, position, artist, name) in rows {
        by_owner.entry(owner).or_default().push((position, artist, name));
    }
    by_owner
        .into_iter()
        .map(|(owner, mut parts)| {
            parts.sort_unstable_by_key(|p| p.0);
            let (artists, names) = parts.into_iter().map(|(_, a, n)| (a, n)).unzip();
            (owner, Credit { names, artists })
        })
        .collect()
}

/// How many of `credits` name each artist, at any position.
fn per_artist(credits: &HashMap<i64, Credit>) -> HashMap<i64, u32> {
    let mut out = HashMap::new();
    for a in credits.values().flat_map(|c| &c.artists) {
        *out.entry(*a).or_default() += 1;
    }
    out
}

/// The artists credited on the recordings of these tracks (track, release, recording, when added).
fn named_on(tracks: &[(i64, i64, i64, i64)], credits: &HashMap<i64, Credit>) -> HashSet<i64> {
    tracks.iter().filter_map(|(_, _, rec, _)| credits.get(rec)).flat_map(|c| c.artists.iter().copied()).collect()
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

/// Parse a table packed by `json_group_array` (see the module docs). A shape mismatch means the
/// query and the tuple type disagree: a bug, reported like any corrupt value.
fn unpack<T: for<'de> serde::Deserialize<'de>>(table: &'static str, json: &str) -> Result<Vec<T>> {
    serde_json::from_str(json).map_err(|e| StoreError::Corrupt { table, column: "(packed rows)", value: e.to_string() })
}

impl Store {
    async fn name_tables(&self) -> Result<NameTables> {
        let db = self.reader();
        // Rows are (owner, text, is_primary), in no particular order. No ORDER BY anywhere here:
        // inside an aggregate it makes SQLite sort the whole table (0.8 s for recording_alias
        // against 0.03 s unordered), and the grouping below needs no order.
        let named = |rows: Vec<NameRow>| names(rows.into_iter().map(|(o, t, p)| (o, t, p != 0)));
        let artist_names = named(unpack(
            "artist_alias",
            &sqlx::query_scalar!(
                r#"SELECT json_group_array(json_array(artist_id, text, is_primary)) AS "j!: String"
                   FROM artist_alias"#
            )
            .fetch_one(db)
            .await?,
        )?);
        let release_names = named(unpack(
            "release_alias",
            &sqlx::query_scalar!(
                r#"SELECT json_group_array(json_array(release_id, text, is_primary)) AS "j!: String"
                   FROM release_alias"#
            )
            .fetch_one(db)
            .await?,
        )?);
        let recording_names = named(unpack(
            "recording_alias",
            &sqlx::query_scalar!(
                r#"SELECT json_group_array(json_array(recording_id, text, is_primary)) AS "j!: String"
                   FROM recording_alias"#
            )
            .fetch_one(db)
            .await?,
        )?);
        // Rows are (owner, position, artist, credited_as); `credits` sorts each owner's by position.
        let release_credits = credits(unpack::<(i64, u32, i64, String)>(
            "release credit",
            &sqlx::query_scalar!(
                r#"SELECT json_group_array(json_array(r.id, c.position, c.artist_id, c.credited_as)) AS "j!: String"
                   FROM release r JOIN artist_credit_part c ON c.credit_id = r.credit_id"#
            )
            .fetch_one(db)
            .await?,
        )?);
        let recording_credits = credits(unpack::<(i64, u32, i64, String)>(
            "recording credit",
            &sqlx::query_scalar!(
                r#"SELECT json_group_array(json_array(r.id, c.position, c.artist_id, c.credited_as)) AS "j!: String"
                   FROM recording r JOIN artist_credit_part c ON c.credit_id = r.credit_id"#
            )
            .fetch_one(db)
            .await?,
        )?);

        Ok(NameTables { artist_names, release_names, recording_names, release_credits, recording_credits })
    }

    /// The playable tracks as (track, release, recording, added_ms), sorted here by track id (the index's final
    /// tie-break is document order).
    async fn track_ids(&self) -> Result<Vec<(i64, i64, i64, i64)>> {
        let mut rows = unpack::<(i64, i64, i64, i64)>(
            "track",
            &sqlx::query_scalar!(
                r#"SELECT json_group_array(json_array(t.id, t.release_id, t.recording_id, rec.created_at)) AS "j!: String"
                   FROM track t JOIN recording rec ON rec.id = t.recording_id
                   JOIN release r ON r.id = t.release_id WHERE rec.hidden = 0 AND r.hidden = 0
                     AND EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1)"#
            )
            .fetch_one(self.reader())
            .await?,
        )?;
        rows.sort_unstable_by_key(|t| t.0);
        Ok(rows)
    }

    /// Every artist, album and track as a search document (chorus-search builds its index from
    /// this). At 100k tracks this is one read of each library table; see docs/design/SEARCH.md.
    pub async fn search_library(&self) -> Result<Library> {
        let db = self.reader();
        let NameTables { artist_names, release_names, recording_names, release_credits, recording_credits } =
            self.name_tables().await?;

        // library_depth: the recordings crediting each artist, at any position.
        let depth = per_artist(&recording_credits);
        let depth_of = |artist: Option<i64>| artist.and_then(|a| depth.get(&a).copied()).unwrap_or(0);

        let track_rows = self.track_ids().await?;

        // Footprints: releases per recording, tracks per release, releases per artist.
        let mut releases_of_recording: HashMap<i64, u32> = HashMap::new();
        let mut tracks_of_release: HashMap<i64, u32> = HashMap::new();
        for &(_, rel, rec, _) in &track_rows {
            *releases_of_recording.entry(rec).or_default() += 1;
            *tracks_of_release.entry(rel).or_default() += 1;
        }
        let releases_of_artist = per_artist(&release_credits);
        let count = |m: &HashMap<i64, u32>, k: i64| m.get(&k).copied().unwrap_or(0);

        // Artists: those credited on a release (the set the artist list shows) or on a song that is here to play: a
        // guest without an album was found by no name until 2026-12-25.
        let on_songs = named_on(&track_rows, &recording_credits);
        let artists = sqlx::query!(r#"SELECT id AS "id!: i64", created_at FROM artist WHERE hidden = 0 ORDER BY id"#)
            .fetch_all(db)
            .await?
            .into_iter()
            .filter(|r| releases_of_artist.contains_key(&r.id) || on_songs.contains(&r.id))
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

        let albums = sqlx::query!(r#"SELECT id AS "id!: i64", created_at FROM release WHERE hidden = 0 ORDER BY id"#)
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
            .map(|(id, rel, rec, added_ms)| {
                let credit = recording_credits.get(&rec);
                let mut fields = Vec::new();
                push_all(&mut fields, Field::Name, recording_names.get(&rec));
                push_all(&mut fields, Field::Credit, credit.map(|c| &c.names));
                push_all(&mut fields, Field::Album, release_names.get(&rel));
                let signals = Signals {
                    library_depth: depth_of(credit.and_then(Credit::first)),
                    added_ms,
                    footprint: count(&releases_of_recording, rec),
                };
                Doc { id, fields, signals }
            })
            .collect();

        Ok(Library { artists, albums, tracks })
    }

    /// The newest change to the *library* (artists, releases, recordings, and their files: a new
    /// track on a known recording and release is only an `assets` change), or 0. The search index
    /// is rebuilt when this moves: it catches writes from other processes too (`chorusd scan`
    /// run beside a server), which the in-process change notifier cannot see.
    pub async fn library_generation(&self) -> Result<i64> {
        generation(&mut *self.reader().acquire().await?).await
    }

    /// When the shared library last changed: the time of [`Self::library_generation`]'s entry.
    pub async fn library_changed_at(&self) -> Result<Option<UnixMs>> {
        // The same WHERE as the index's, for the same reason.
        let at = sqlx::query_scalar!(
            r#"SELECT at FROM change WHERE entity IN ('artist', 'release', 'recording', 'assets')
               ORDER BY seq DESC LIMIT 1"#
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(at.map(UnixMs))
    }
}

/// [`Store::library_generation`], on this connection.
pub(crate) async fn generation(conn: &mut sqlx::sqlite::SqliteConnection) -> Result<i64> {
    // The partial index `change_library` holds only these entities (the WHERE must stay the
    // index's, word for word, for SQLite to use it): one index entry, however many listens
    // and likes came after the last library change.
    Ok(sqlx::query_scalar!(
        r#"SELECT seq AS "seq!: i64" FROM change WHERE entity IN ('artist', 'release', 'recording', 'assets')
               ORDER BY seq DESC LIMIT 1"#
    )
    .fetch_optional(conn)
    .await?
    .unwrap_or(0))
}
