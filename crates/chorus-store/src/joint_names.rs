//! Several artists filed as one, because their names came in one text before the library knew them (rules in
//! `chorus_domain::joint`). Each such name becomes a credit rule, as a person makes one: what is printed
//! stays, the songs stand with each of the artists, whatever comes later is read the same way, and the journal
//! undoes it. A name that ever had a rule is left alone, so that one undone stays undone.

use std::collections::HashMap;

use chorus_domain::identity::Evidence;
use chorus_domain::joint::{Alone, several_in};
use chorus_domain::key::NameKey;
use chorus_domain::split::NamePart;
use sqlx::sqlite::SqliteConnection;

use crate::merge::{Actor, Edit};
use crate::{Result, WriteTx};

#[derive(sqlx::FromRow)]
struct Printed {
    text: String,
    songs: i64,
}

/// What every artist has alone, by the keys of its names; of two of one name, the one with more.
async fn alone(conn: &mut SqliteConnection) -> Result<HashMap<NameKey, Alone>> {
    // Counted apart from the names: joined to them, the counts were gone through once for every name, 15 s each time.
    let songs: HashMap<i64, i64> = sqlx::query_as(
        "SELECT s.artist_id, COUNT(*)
           FROM (SELECT credit_id, min(artist_id) AS artist_id FROM artist_credit_part GROUP BY credit_id HAVING COUNT(*) = 1) s
           JOIN recording r ON r.credit_id = s.credit_id
          GROUP BY s.artist_id",
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();
    let named: Vec<(String, i64, bool)> = sqlx::query_as(
        "SELECT n.key, a.id, a.mbid IS NOT NULL OR EXISTS (SELECT 1 FROM source_link l
                  WHERE l.artist_id = a.id AND l.source = 'musicbrainz' AND l.state = 'linked' AND l.method <> 'text')
           FROM artist a JOIN artist_alias n ON n.artist_id = a.id",
    )
    .fetch_all(conn)
    .await?;
    let rows = named.into_iter().map(|(key, id, known)| (key, songs.get(&id).copied().unwrap_or(0), known));
    let mut out: HashMap<NameKey, Alone> = HashMap::new();
    for (key, songs, in_musicbrainz) in rows {
        let found = Alone { songs: usize::try_from(songs).unwrap_or_default(), in_musicbrainz };
        let known = out.entry(NameKey::from_stored(key)).or_default();
        if known.songs <= found.songs {
            *known = found;
        }
    }
    Ok(out)
}

/// The printed names that hold several artists, each with its parts. None MusicBrainz knows as one artist, none
/// a person loves or rates as one, none that had a rule.
pub(crate) async fn joint_names(conn: &mut SqliteConnection) -> Result<Vec<(String, Vec<NamePart>)>> {
    let printed: Vec<Printed> = sqlx::query_as(
        "SELECT p.credited_as AS text, COUNT(DISTINCT r.id) AS songs
           FROM artist_credit_part p JOIN artist a ON a.id = p.artist_id LEFT JOIN recording r ON r.credit_id = p.credit_id
          WHERE a.mbid IS NULL AND a.disambiguation IS NULL AND instr(trim(p.credited_as), ' ') > 0
            AND NOT EXISTS (SELECT 1 FROM source_link l WHERE l.artist_id = a.id AND l.source = 'musicbrainz'
                             AND l.state = 'linked' AND l.method <> 'text')
            AND NOT EXISTS (SELECT 1 FROM star s WHERE s.artist_id = a.id)
            AND NOT EXISTS (SELECT 1 FROM rating s WHERE s.artist_id = a.id)
            -- The rules are read once: asked for each name, this held the one writing connection for 11 to 25 s.
            AND p.credited_as NOT IN (SELECT json_extract(e.payload, '$.value') FROM event e
                                       WHERE e.kind = 'credit_rule' AND json_extract(e.payload, '$.value') IS NOT NULL)
          GROUP BY p.credited_as ORDER BY p.credited_as",
    )
    .fetch_all(&mut *conn)
    .await?;
    let alone = alone(conn).await?;
    let read = |p: Printed| {
        let songs = usize::try_from(p.songs).unwrap_or(usize::MAX);
        several_in(&p.text, songs, |k| alone.get(k).copied()).map(|parts| (p.text, parts))
    };
    Ok(printed.into_iter().filter_map(read).collect())
}

impl WriteTx {
    /// Part the names that hold several artists; returns how many.
    pub(crate) async fn part_joint_names(&mut self) -> Result<u64> {
        let found = joint_names(self.conn()).await?;
        self.part(found).await
    }

    /// Part these names, as [`joint_names`] found them; returns how many.
    pub(crate) async fn part(&mut self, names: Vec<(String, Vec<NamePart>)>) -> Result<u64> {
        let mut parted = 0;
        for (text, parts) in names {
            let why = vec![Evidence::Text { core: text.clone() }];
            self.edit_because(&Edit::CreditRule { text, parts }, &Actor::Auto, why).await?;
            parted += 1;
        }
        Ok(parted)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::identify::tests::{count, identify};
    use crate::merge::Actor;
    use crate::testutil::{add_file, artist, file, store};
    use crate::{Store, TagArtist};

    async fn song(store: &Store, path: &str, by: TagArtist, title: &str) {
        let mut f = file(path, title, 1, Codec::Opus);
        f.tags.album = title.into();
        f.tags.artists = vec![by.clone()];
        f.tags.album_artists = vec![by];
        add_file(store, &f).await;
    }

    const JOINT: &str = "SELECT COUNT(*) FROM artist_credit_part WHERE credited_as = 'Ana Ríos & The Lanterns'";

    /// "A & B" came in before either was known; then both turned out to be artists of their own.
    #[tokio::test]
    async fn two_known_artists_in_one_name_are_parted_and_stay_joined_when_undone() {
        let (store, _dir) = store().await;
        song(&store, "0.opus", artist("Ana Ríos & The Lanterns"), "Marea").await;
        song(&store, "1.opus", artist("Hall & Oates"), "Niebla").await;
        assert_eq!(identify(&store).await.names_parted, 0, "nobody is known alone yet");
        let ana = TagArtist {
            mbid: Some(chorus_domain::id::Mbid::parse("9c9f1380-2516-4fc9-a3e6-f9f61941d090").unwrap()),
            ..artist("Ana Ríos")
        };
        for (path, by, title) in [
            ("2.opus", ana.clone(), "Faro"),
            ("3.opus", ana, "Puerto"),
            ("4.opus", artist("The Lanterns"), "Harbour"),
            ("5.opus", artist("The Lanterns"), "Dock"),
        ] {
            song(&store, path, by, title).await;
        }
        assert_eq!(identify(&store).await.names_parted, 1);
        assert_eq!(count(&store, JOINT).await, 0);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM artist").await, 3, "Ana, the Lanterns, and the duo");

        // The same text again is read the same way.
        song(&store, "6.opus", artist("Ana Ríos & The Lanterns"), "Muelle").await;
        assert_eq!(count(&store, JOINT).await, 0);

        let event: i64 = sqlx::query_scalar("SELECT id FROM event WHERE kind = 'credit_rule'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert!(count(&store, JOINT).await > 0);
        assert_eq!(identify(&store).await.names_parted, 0, "a person took it back");
    }
}
