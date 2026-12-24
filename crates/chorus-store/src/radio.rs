//! The running radio of a user, what it asks of the library, and the plays it learns from
//! (docs/design/RADIO.md); what a user said by hand is `said.rs`. The rules are `chorus_domain::radio`'s.

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Recording};
use chorus_domain::id::{Id, Mbid, TrackUid, UserId};
use chorus_domain::listen::EndReason;
use chorus_domain::time::UnixMs;

use crate::{Named, Result, Store, StoreError, WriteTx};

/// The recording, its first artist, when it began, how much was heard, how long it is, and how it ended.
type PlayedRow = (i64, Option<i64>, i64, i64, Option<i64>, String);

/// One playthrough, as far as a radio learns from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayedThrough {
    pub recording: Id<Recording>,
    /// The main artist; `None` for a song without a credit.
    pub artist: Option<Id<Artist>>,
    pub at: UnixMs,
    pub heard_ms: u64,
    pub duration_ms: Option<u64>,
    pub ended: EndReason,
}

/// An artist's names for a radio: what it plays, by who says so.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistGenres {
    /// Set by hand, else people's tags (MusicBrainz, ListenBrainz).
    pub said: Vec<String>,
    /// What only a catalogue or a file says.
    pub hinted: Vec<String>,
}

fn radio_artist((id, mbid, name, key): (i64, Option<String>, String, String)) -> RadioArtist {
    RadioArtist { id: Id::from_raw(id), mbid, name, key }
}

fn list<T: Copy + Into<i64>>(ids: &[T]) -> String {
    let ids: Vec<String> = ids.iter().map(|i| Into::<i64>::into(*i).to_string()).collect();
    format!("[{}]", ids.join(","))
}

/// An artist of the library, as the map of music looks for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioArtist {
    pub id: Id<Artist>,
    pub mbid: Option<String>,
    pub name: String,
    pub key: String,
}

impl WriteTx {
    /// The user's radio as it is kept at this moment.
    pub async fn radio(&mut self, user: UserId) -> Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT body FROM radio WHERE user_id = ?")
            .bind(user.raw())
            .fetch_optional(self.conn())
            .await?)
    }

    /// Keep the user's running radio, as its own text.
    pub async fn put_radio(&mut self, user: UserId, body: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO radio (user_id, body, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (user_id) DO UPDATE SET body = excluded.body, updated_at = excluded.updated_at",
        )
        .bind(user.raw())
        .bind(body)
        .bind(self.now().0)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// What something is called. A playlist the user may not see isn't there, nor to a guest a song they never
    /// reached.
    pub async fn name_of(&self, user: UserId, what: Named) -> Result<String> {
        if let Named::Track(t) = what
            && self.is_guest(user).await?
        {
            let own = sqlx::query_scalar(
                "SELECT g.title FROM track t JOIN guest_song g ON g.recording_id = t.recording_id AND g.user_id = ? WHERE t.id = ?",
            );
            let name = own.bind(user.raw()).bind(t.raw()).fetch_optional(self.reader()).await?;
            return name.ok_or(StoreError::NotFound("item"));
        }
        let (from, id) = match what {
            Named::Artist(a) => ("SELECT text FROM artist_alias WHERE is_primary = 1 AND artist_id = ?", a.raw()),
            Named::Track(t) => ("SELECT title FROM track WHERE id = ?", t.raw()),
            Named::Album(r) => ("SELECT text FROM release_alias WHERE is_primary = 1 AND release_id = ?", r.raw()),
            Named::Genre(g) => ("SELECT name FROM genre WHERE id = ?", g.raw()),
            Named::Playlist(l) => {
                self.require_seen(user, l).await?;
                ("SELECT name FROM playlist WHERE id = ?", l.raw())
            }
        };
        let name = sqlx::query_scalar(from).bind(id).fetch_optional(self.reader()).await?;
        name.ok_or(StoreError::NotFound("item"))
    }

    /// The main artists of something a radio starts from, those with the most songs in it first.
    pub async fn main_artists(&self, of: Named, most: u32) -> Result<Vec<RadioArtist>> {
        let (from, id) = match of {
            Named::Artist(a) => ("SELECT ?1 AS artist", a.raw()),
            Named::Track(t) => (
                "SELECT p.artist_id AS artist FROM track t JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
                  WHERE t.id = ?1",
                t.raw(),
            ),
            Named::Album(r) => (
                "SELECT p.artist_id AS artist FROM track t JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
                  WHERE t.release_id = ?1",
                r.raw(),
            ),
            Named::Playlist(l) => (
                "SELECT p.artist_id AS artist FROM playlist_entry e JOIN recording c ON c.id = e.recording_id
                   JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0 WHERE e.playlist_id = ?1",
                l.raw(),
            ),
            Named::Genre(g) => (
                "SELECT p.artist_id AS artist FROM track_genre g JOIN track t ON t.id = g.track_id
                   JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0 WHERE g.genre_id = ?1",
                g.raw(),
            ),
        };
        let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT a.id, a.mbid, l.text, l.key FROM (SELECT artist, count(*) AS n FROM ({from}) GROUP BY artist) f
               JOIN artist a ON a.id = f.artist JOIN artist_alias l ON l.artist_id = a.id AND l.is_primary = 1
              ORDER BY f.n DESC, a.id LIMIT ?2"
        )))
        .bind(id)
        .bind(most)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(radio_artist).collect())
    }

    /// These artists in their order, those that are gone left out.
    pub async fn radio_artists(&self, ids: &[i64]) -> Result<Vec<RadioArtist>> {
        let rows = sqlx::query_as(
            "SELECT a.id, a.mbid, l.text, l.key FROM json_each(?) j JOIN artist a ON a.id = j.value
               JOIN artist_alias l ON l.artist_id = a.id AND l.is_primary = 1 ORDER BY j.key",
        )
        .bind(list(ids))
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(radio_artist).collect())
    }

    /// The library's artists among `(mbid, name key)`, by their places: by the id, else by a name nobody else has.
    pub async fn artists_on_map(&self, names: &[(Option<String>, String)]) -> Result<HashMap<usize, RadioArtist>> {
        type Row = (i64, i64, Option<String>, String, String);
        let asked = serde_json::to_string(names).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let rows: Vec<Row> = sqlx::query_as(
            "WITH asked AS MATERIALIZED (SELECT key AS at, json_extract(value, '$[0]') AS mbid, json_extract(value, '$[1]') AS name FROM json_each(?1)),
                  found AS (
                    SELECT q.at, a.id FROM asked q JOIN artist a ON a.mbid = q.mbid
                    UNION
                    SELECT q.at, max(l.artist_id) FROM asked q JOIN artist_alias l ON l.key = q.name JOIN artist a ON a.id = l.artist_id
                     WHERE (a.mbid IS NULL OR q.mbid IS NULL) AND NOT EXISTS (SELECT 1 FROM artist b WHERE b.mbid = q.mbid)
                     GROUP BY q.at HAVING count(DISTINCT l.artist_id) = 1)
             SELECT f.at, a.id, a.mbid, l.text, l.key FROM found f JOIN artist a ON a.id = f.id
               JOIN artist_alias l ON l.artist_id = a.id AND l.is_primary = 1",
        )
        .bind(asked)
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(at, id, mbid, name, key)| {
                Some((usize::try_from(at).ok()?, radio_artist((id, mbid, name, key))))
            })
            .collect())
    }

    /// The user's radio as it was kept.
    pub async fn radio(&self, user: UserId) -> Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT body FROM radio WHERE user_id = ?")
            .bind(user.raw())
            .fetch_optional(self.reader())
            .await?)
    }

    /// The user's playthroughs that ended since `since`, the oldest first. One that still plays says nothing. When a
    /// play began is the word of the app's clock: one up to a day behind the server's leaves out nothing it told since.
    pub async fn played_through(&self, user: UserId, since: UnixMs) -> Result<Vec<PlayedThrough>> {
        let rows: Vec<PlayedRow> = sqlx::query_as(
            "SELECT y.recording_id, p.artist_id, y.started_at, y.heard_ms, y.duration_ms, y.ended
               FROM play y JOIN recording c ON c.id = y.recording_id
               LEFT JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
              WHERE y.user_id = ?1 AND y.started_at >= ?2 - 86400000 AND (y.started_at >= ?2 OR y.updated_at >= ?2) AND y.ended IS NOT NULL
              ORDER BY y.started_at, y.id",
        )
        .bind(user.raw())
        .bind(since.0)
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(recording, artist, at, heard, duration, ended)| {
                Some(PlayedThrough {
                    recording: Id::from_raw(recording),
                    artist: artist.map(Id::from_raw),
                    at: UnixMs(at),
                    heard_ms: u64::try_from(heard).unwrap_or(0),
                    duration_ms: duration.and_then(|d| u64::try_from(d).ok()),
                    ended: EndReason::parse(&ended)?,
                })
            })
            .collect())
    }

    /// The recordings of tracks, those that are gone left out.
    pub async fn recordings_of_tracks(&self, tracks: &[TrackUid]) -> Result<HashMap<TrackUid, Id<Recording>>> {
        let asked = serde_json::to_string(tracks).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT uuid, recording_id FROM track WHERE uuid IN (SELECT value FROM json_each(?))")
                .bind(asked)
                .fetch_all(self.reader())
                .await?;
        rows.into_iter().map(|(t, r)| Ok((crate::browse::uid_of("track", t)?, Id::from_raw(r)))).collect()
    }

    /// Artists' names, those that are gone left out.
    pub async fn names_of_artists(&self, artists: &[Id<Artist>]) -> Result<HashMap<Id<Artist>, String>> {
        let ids: Vec<i64> = artists.iter().map(|a| a.raw()).collect();
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT artist_id, text FROM artist_alias WHERE is_primary = 1 AND artist_id IN (SELECT value FROM json_each(?))",
        )
        .bind(list(&ids))
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(a, name)| (Id::from_raw(a), name)).collect())
    }

    /// Artists' MusicBrainz ids, those without one left out.
    pub async fn mbids_of_artists(&self, artists: &[Id<Artist>]) -> Result<Vec<(Id<Artist>, Mbid<Artist>)>> {
        let ids: Vec<i64> = artists.iter().map(|a| a.raw()).collect();
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, mbid FROM artist WHERE mbid IS NOT NULL AND id IN (SELECT value FROM json_each(?))",
        )
        .bind(list(&ids))
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|(a, m)| Ok((Id::from_raw(a), crate::artist_graph::mbid("artist", &m)?))).collect()
    }

    /// The genres of artists. What was set by hand beats people's tags, and those beat a catalogue's word, which
    /// then is a hint: a catalogue has a folk band as a singer-songwriter (owner, 2026-12-23).
    pub async fn artist_genres(&self, artists: &[Id<Artist>]) -> Result<HashMap<Id<Artist>, ArtistGenres>> {
        let ids = list(&artists.iter().map(|a| a.raw()).collect::<Vec<_>>());
        let rows: Vec<(i64, String, String, f64)> = sqlx::query_as(
            "SELECT e.artist_id, coalesce(g.name, t.name), e.source, max(e.weight)
               FROM json_each(?1) j JOIN entity_tag e ON e.artist_id = j.value AND e.source <> 'user'
               JOIN tag t ON t.id = e.tag_id
               LEFT JOIN tag_genre tg ON tg.tag_id = t.id LEFT JOIN genre g ON g.id = tg.genre_id
              WHERE ifnull(g.hidden, 0) = 0
              GROUP BY 1, 2, 3 ORDER BY 1, 4 DESC, 2",
        )
        .bind(&ids)
        .fetch_all(self.reader())
        .await?;
        let mut all: HashMap<Id<Artist>, [Vec<String>; 2]> = HashMap::new();
        for (artist, name, source, weight) in rows {
            // One vote among twenty is a joke or a mistake.
            let people = matches!(source.as_str(), "musicbrainz" | "listenbrainz") && weight >= 0.25;
            let of = &mut all.entry(Id::from_raw(artist)).or_default()[usize::from(!people)];
            if !of.contains(&name) {
                of.push(name);
            }
        }
        let mut out: HashMap<_, _> = all
            .into_iter()
            .map(|(artist, [people, others])| {
                let genres = if people.is_empty() {
                    ArtistGenres { said: others, hinted: Vec::new() }
                } else {
                    ArtistGenres { hinted: others.into_iter().filter(|g| !people.contains(g)).collect(), said: people }
                };
                (artist, genres)
            })
            .collect();
        let by_hand: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, value FROM user_override WHERE entity = 'artist' AND field = 'genre' AND id IN (SELECT value FROM json_each(?))",
        )
        .bind(&ids)
        .fetch_all(self.reader())
        .await?;
        for (artist, value) in by_hand {
            let said = serde_json::from_str(&value).map_err(|_| StoreError::Corrupt {
                table: "user_override",
                column: "value",
                value,
            })?;
            out.insert(Id::from_raw(artist), ArtistGenres { said, hinted: Vec::new() });
        }
        Ok(out)
    }

    /// What artists play, as their page says it: the strongest five.
    pub async fn genres_shown(&self, artists: &[Id<Artist>]) -> Result<HashMap<Id<Artist>, Vec<String>>> {
        let all = self.artist_genres(artists).await?;
        Ok(all.into_iter().map(|(a, g)| (a, g.said.into_iter().take(5).collect())).collect())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::queue::tests::two_tracks;
    use crate::testutil::store;

    pub(crate) async fn burial(store: &Store) -> Id<Artist> {
        let id: i64 = sqlx::query_scalar("SELECT artist_id FROM artist_alias WHERE text = 'Burial'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        Id::from_raw(id)
    }

    #[tokio::test]
    async fn artists_are_found_by_their_id_or_by_a_name_only_they_have() {
        let (store, _dir) = store().await;
        let (user, a, _) = two_tracks(&store).await;
        let artist = burial(&store).await;
        let named = store.named(&[a.uuid()]).await.unwrap()[&a.uuid()];
        assert_eq!(store.name_of(user, named).await.unwrap(), "Untitled");
        let mains = store.main_artists(named, 5).await.unwrap();
        assert_eq!(mains.iter().map(|m| (m.id, m.name.as_str())).collect::<Vec<_>>(), [(artist, "Burial")]);

        let key = mains[0].key.clone();
        let ask = [(None, "nobody".to_owned()), (Some("an id the library lacks".to_owned()), key)];
        let found = store.artists_on_map(&ask).await.unwrap();
        assert_eq!(found.into_iter().map(|(at, a)| (at, a.id)).collect::<Vec<_>>(), [(1, artist)]);
    }

    /// A radio starts from each of these, and says what it is called.
    #[tokio::test]
    async fn everything_a_radio_starts_from_has_a_name() {
        let (store, _dir) = store().await;
        let (user, a, _) = two_tracks(&store).await;
        let Named::Track(track) = store.named(&[a.uuid()]).await.unwrap()[&a.uuid()] else { panic!("a song") };
        let album: i64 = sqlx::query_scalar("SELECT release_id FROM track WHERE id = ?")
            .bind(track.raw())
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        let genre: i64 = sqlx::query_scalar("INSERT INTO genre (uuid, name) VALUES (?, 'night bus') RETURNING id")
            .bind(crate::library::public_id())
            .fetch_one(tx.conn())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        for (from, name) in [
            (Named::Track(track), "Untitled"),
            (Named::Album(Id::from_raw(album)), "Untrue"),
            (Named::Artist(burial(&store).await), "Burial"),
            (Named::Genre(Id::from_raw(genre)), "night bus"),
        ] {
            assert_eq!(store.name_of(user, from).await.unwrap(), name);
        }
        let mains = store.main_artists(Named::Album(Id::from_raw(album)), 5).await.unwrap();
        assert_eq!(mains.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Burial"]);
    }

    #[tokio::test]
    async fn a_guest_is_told_nothing_of_a_song_they_never_reached() {
        let (store, _dir) = store().await;
        let (_, a, _) = two_tracks(&store).await;
        let artist = burial(&store).await;
        let mut tx = store.write().await.unwrap();
        let guest = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(
            store.radio_candidates(guest, &[artist]).await.unwrap().len(),
            2,
            "a member's radio plays the library"
        );
        let mut tx = store.write().await.unwrap();
        tx.set_guest(guest, true).await.unwrap();
        tx.commit().await.unwrap();
        let named = store.named(&[a.uuid()]).await.unwrap()[&a.uuid()];
        assert!(store.name_of(guest, named).await.is_err());
        assert!(!store.guest_met(guest, artist).await.unwrap());
        assert_eq!(store.radio_candidates(guest, &[artist]).await.unwrap(), []);
    }

    /// The start of a play is the app's word, and its clock may be behind.
    #[tokio::test]
    async fn plays_by_a_clock_that_is_behind_are_learned_from() {
        const MINUTE: i64 = 60_000;
        let (store, _dir) = store().await;
        let (user, ..) = two_tracks(&store).await;
        let since = 1_000 * 24 * 60 * MINUTE;
        let mut tx = store.write().await.unwrap();
        let phone = tx.ensure_browser_device(user).await.unwrap();
        // Began by the app's clock, and was last told of by the server's.
        let plays =
            [(since - 5 * MINUTE, since + MINUTE), (since - 5 * MINUTE, since - MINUTE), (since + 1, since + 2)];
        for (n, (at, told)) in plays.into_iter().enumerate() {
            sqlx::query(
                "INSERT INTO play (id, user_id, device_id, recording_id, started_at, ended, updated_at)
                 VALUES (?, ?, ?, (SELECT min(id) FROM recording), ?, 'completed', ?)",
            )
            .bind(format!("{n:036}"))
            .bind(user.raw())
            .bind(phone.raw())
            .bind(at)
            .bind(told)
            .execute(tx.conn())
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();
        let heard = store.played_through(user, UnixMs(since)).await.unwrap();
        assert_eq!(heard.iter().map(|p| p.at.0).collect::<Vec<_>>(), [since - 5 * MINUTE, since + 1]);
    }
}
