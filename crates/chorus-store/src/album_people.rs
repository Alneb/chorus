//! Who took part in the albums and their songs, as Discogs' public file says [G-487]. Apart from `credit_role`, whose
//! people are artists of the library.

use std::collections::HashMap;

use chorus_domain::catalog::CreditRole;
use chorus_domain::entity::{Artist, Recording, Release};
use chorus_domain::id::{Id, Uid};
use chorus_domain::key::NameKey;
use chorus_metadata::people::{Album, Found, Person};

use crate::browse::uid_of;
use crate::catalog::wire;
use crate::{Result, Store, WriteTx};

/// What an edition at Discogs says of one of the library's albums.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumPeople {
    /// The edition's number at Discogs.
    pub edition: u64,
    /// Said of the whole album, in the edition's order.
    pub people: Vec<Person>,
    pub songs: HashMap<Uid<Recording>, Vec<Person>>,
    /// The artists the album already names, by name: nobody else is taken to be one of the people.
    pub artists: HashMap<NameKey, Uid<Artist>>,
}

/// Recording, Discogs' number, name, credited as, role, what more.
type StoredPerson = (Option<String>, i64, String, Option<String>, String, Option<String>);

impl Store {
    /// The library's own albums with their songs, to be looked for in the file.
    pub async fn albums_to_credit(&self) -> Result<Vec<Album>> {
        let rows: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
            "SELECT r.id, p.credited_as, a.text, r.barcode FROM release r
             JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
             JOIN artist_credit_part p ON p.credit_id = r.credit_id AND p.position = 0
             WHERE r.owned = 1 ORDER BY r.id",
        )
        .fetch_all(self.reader())
        .await?;
        let songs: Vec<(i64, i64, String)> = sqlx::query_as(
            "SELECT t.release_id, t.recording_id, max(t.title) FROM track t JOIN release r ON r.id = t.release_id
             WHERE r.owned = 1 GROUP BY t.release_id, t.recording_id ORDER BY min(t.id)",
        )
        .fetch_all(self.reader())
        .await?;
        let mut of: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
        for (release, recording, title) in songs {
            of.entry(release).or_default().push((recording, title));
        }
        let album = |(id, artist, title, barcode)| {
            let songs = of.remove(&id).unwrap_or_default();
            Album { id, artist, title, barcode, songs }
        };
        Ok(rows.into_iter().map(album).collect())
    }

    /// The file the kept people were read from, by its day ("20261201").
    pub async fn album_people_file(&self) -> Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT max(file) FROM album_people").fetch_one(self.reader()).await?)
    }

    /// Who took part in an album and in those of its songs that are here.
    pub async fn album_people(&self, release: Id<Release>) -> Result<Option<AlbumPeople>> {
        let edition: Option<i64> = sqlx::query_scalar(
            "SELECT p.discogs_id FROM album_people p JOIN release r ON r.id = p.release_id
             WHERE p.release_id = ? AND r.owned = 1",
        )
        .bind(release.raw())
        .fetch_optional(self.reader())
        .await?;
        let Some(edition) = edition else { return Ok(None) };
        let rows: Vec<StoredPerson> = sqlx::query_as(
            "SELECT r.uuid, p.discogs_id, p.name, p.credited_as, p.role, p.what FROM album_person p
             LEFT JOIN recording r ON r.id = p.recording_id
             WHERE p.release_id = ? AND (p.recording_id IS NULL OR r.owned = 1) ORDER BY p.id",
        )
        .bind(release.raw())
        .fetch_all(self.reader())
        .await?;
        let mut out = AlbumPeople {
            edition: edition.unsigned_abs(),
            people: Vec::new(),
            songs: HashMap::new(),
            artists: HashMap::new(),
        };
        for (song, id, name, credited_as, role, what) in rows {
            let role = wire("album_person", "role", role, CreditRole::parse)?;
            let person = Person { id: id.unsigned_abs(), name, credited_as, role, what };
            match song {
                None => out.people.push(person),
                Some(song) => out.songs.entry(uid_of("recording", song)?).or_default().push(person),
            }
        }
        out.artists = self.artists_on(release).await?;
        Ok(Some(out))
    }
}

impl Store {
    /// Who an album and its songs already name, by each of their names; a name two of them share is nobody's.
    async fn artists_on(&self, release: Id<Release>) -> Result<HashMap<NameKey, Uid<Artist>>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "WITH song AS (SELECT t.credit_id, r.id, r.credit_id AS own FROM track t JOIN recording r ON r.id = t.recording_id
                           WHERE t.release_id = ?1),
                  here AS (SELECT p.artist_id FROM artist_credit_part p
                             WHERE p.credit_id IN (SELECT credit_id FROM release WHERE id = ?1
                                                   UNION SELECT credit_id FROM song UNION SELECT own FROM song)
                           UNION SELECT c.artist_id FROM credit_role c WHERE c.recording_id IN (SELECT id FROM song))
             SELECT DISTINCT n.key, a.uuid FROM here h JOIN artist a ON a.id = h.artist_id AND a.hidden = 0
             JOIN artist_alias n ON n.artist_id = a.id",
        )
        .bind(release.raw())
        .fetch_all(self.reader())
        .await?;
        let mut named: HashMap<NameKey, Vec<String>> = HashMap::new();
        for (key, uuid) in rows {
            named.entry(NameKey::from_stored(key)).or_default().push(uuid);
        }
        let one = |(key, mut uuids): (NameKey, Vec<String>)| match (uuids.pop(), uuids.is_empty()) {
            (Some(uuid), true) => Some(uid_of("artist", uuid).map(|uid| (key, uid))),
            _ => None,
        };
        named.into_iter().filter_map(one).collect()
    }
}

impl WriteTx {
    /// Keep what `file` says of the albums, in place of everything an earlier one said. An album or a song that went
    /// while the file was read is passed over.
    pub async fn put_album_people(&mut self, file: &str, found: &[Found]) -> Result<()> {
        sqlx::query("DELETE FROM album_people").execute(self.conn()).await?;
        for f in found {
            let kept = sqlx::query(
                "INSERT INTO album_people (release_id, discogs_id, file) SELECT id, ?2, ?3 FROM release WHERE id = ?1",
            )
            .bind(f.album)
            .bind(number(f.edition))
            .bind(file)
            .execute(self.conn())
            .await?;
            if kept.rows_affected() == 0 {
                continue;
            }
            for person in &f.people {
                self.put_album_person(f.album, None, person).await?;
            }
            for (song, people) in &f.songs {
                for person in people {
                    self.put_album_person(f.album, Some(*song), person).await?;
                }
            }
        }
        Ok(())
    }

    async fn put_album_person(&mut self, album: i64, song: Option<i64>, person: &Person) -> Result<()> {
        sqlx::query(
            "INSERT INTO album_person (release_id, recording_id, discogs_id, name, credited_as, role, what)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE ?2 IS NULL OR EXISTS (SELECT 1 FROM recording WHERE id = ?2)",
        )
        .bind(album)
        .bind(song)
        .bind(number(person.id))
        .bind(&person.name)
        .bind(&person.credited_as)
        .bind(person.role.as_str())
        .bind(&person.what)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

fn number(id: u64) -> i64 {
    i64::try_from(id).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};

    fn person(name: &str, role: CreditRole) -> Person {
        Person { id: 7, name: name.into(), credited_as: None, role, what: Some("guitar".into()) }
    }

    #[tokio::test]
    async fn an_albums_people_are_kept_and_replaced_by_the_next_file() {
        let (store, _dir) = store().await;
        let mut f = file("Quay/1.opus", "Ebb", 1, Codec::Opus);
        f.tags.people = vec![(CreditRole::Producer, artist("Ana"))];
        let (song, _) = add_file(&store, &f).await;
        let uuid: String = sqlx::query_scalar("SELECT uuid FROM recording").fetch_one(store.reader()).await.unwrap();
        let song_uid = uid_of("recording", uuid).unwrap();
        let albums = store.albums_to_credit().await.unwrap();
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].songs, [(song.raw(), "Ebb".to_owned())]);
        let release = Id::from_raw(albums[0].id);
        assert_eq!(store.album_people(release).await.unwrap(), None);

        let mut found = Found {
            album: albums[0].id,
            edition: 77,
            people: vec![person("Ana", CreditRole::Producer)],
            songs: vec![
                (song.raw(), vec![person("Jo", CreditRole::Performer)]),
                (999, vec![person("Lu", CreditRole::Mixer)]),
            ],
        };
        let gone = Found { album: 999, ..found.clone() };
        let mut tx = store.write().await.unwrap();
        tx.put_album_people("20261201", &[found.clone(), gone]).await.unwrap();
        tx.commit().await.unwrap();
        let kept = store.album_people(release).await.unwrap().unwrap();
        assert_eq!((kept.edition, &kept.people), (77, &found.people));
        assert_eq!(
            kept.songs,
            HashMap::from([(song_uid, vec![person("Jo", CreditRole::Performer)])]),
            "no song of nobody's"
        );
        assert_eq!(store.album_people_file().await.unwrap().as_deref(), Some("20261201"));
        assert!(kept.artists.contains_key(&NameKey::artist("Ana")), "the file names Ana as well");
        assert!(!kept.artists.contains_key(&NameKey::artist("Jo")));
        assert!(store.artists().await.unwrap().iter().all(|a| a.name != "Ana" && a.name != "Jo"));

        found.people.clear();
        found.songs.clear();
        let mut tx = store.write().await.unwrap();
        tx.put_album_people("20270101", &[found]).await.unwrap();
        tx.commit().await.unwrap();
        let kept = store.album_people(release).await.unwrap().unwrap();
        assert_eq!((kept.people.len(), kept.songs.len()), (0, 0));
    }
}
