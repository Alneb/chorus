//! Artists no source knows yet, with what could tell them from their namesakes [G-102].

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chorus_domain::entity::Artist;
use chorus_domain::id::Id;
use chorus_domain::key::NameKey;
use chorus_metadata::model::{EntityKind, Source};

use crate::scrobble::corrupt;
use crate::{Result, Store, WriteTx};

/// An artist to look for by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistToFind {
    pub artist: Id<Artist>,
    pub name: String,
    /// Titles of some of their albums here.
    pub albums: Vec<String>,
}

/// An artist without a MusicBrainz id, by their primary name's key, with the titles of their songs here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownArtist {
    pub artist: Id<Artist>,
    pub key: String,
    pub songs: Vec<String>,
}

/// An artist without a MusicBrainz id who has songs at another source, to learn there who they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistOfSongs {
    pub artist: Id<Artist>,
    /// The key to remember MusicBrainz's answer about them by ([`WriteTx::put_lookup`]).
    pub question: String,
    /// Every name known for them.
    pub names: Vec<String>,
    /// The source's ids of some songs that credit them, those found by an ISRC first.
    pub songs: Vec<String>,
}

/// An artist's name and the one MusicBrainz id a listen of theirs came with.
type HeardAs = (i64, String, String, String);

impl Store {
    /// Artists that nothing but a guess says who they are at MusicBrainz, by id after `after`. A pair a person
    /// refused stays refused when it is linked ([`WriteTx::link_source`]).
    pub async fn unknown_artists(&self, after: i64, limit: u32) -> Result<Vec<UnknownArtist>> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT a.id, n.key,
                    (SELECT json_group_array(DISTINCT t.text) FROM artist_credit_part p
                       JOIN recording r ON r.credit_id = p.credit_id
                       JOIN recording_alias t ON t.recording_id = r.id WHERE p.artist_id = a.id)
               FROM artist a JOIN artist_alias n ON n.artist_id = a.id AND n.is_primary = 1
              WHERE a.id > ?1 AND a.mbid IS NULL AND n.key <> ''
                AND NOT EXISTS (SELECT 1 FROM source_link l WHERE l.artist_id = a.id AND l.source = 'musicbrainz'
                                   AND l.state = 'linked' AND l.method <> 'text')
              ORDER BY a.id LIMIT ?2",
        )
        .bind(after)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(id, key, songs)| {
                let songs = serde_json::from_str(&songs).map_err(|_| corrupt("recording_alias", "text", songs))?;
                Ok(UnknownArtist { artist: Id::from_raw(id), key, songs })
            })
            .collect()
    }

    /// Artists that nothing but a guess says who they are at MusicBrainz, with songs linked at `source`: those whom
    /// MusicBrainz wasn't asked about by them, or not for a while.
    pub async fn artists_with_songs_at(&self, source: Source, limit: u32) -> Result<Vec<ArtistOfSongs>> {
        let rows: Vec<(i64, String, String, String)> = sqlx::query_as(WITH_SONGS_AT)
            .bind(source.as_str())
            .bind(crate::now().0)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?;
        let read = |column, list: String| serde_json::from_str(&list).map_err(|_| corrupt("artist", column, list));
        rows.into_iter()
            .map(|(id, question, names, songs)| {
                let (names, songs) = (read("names", names)?, read("songs", songs)?);
                Ok(ArtistOfSongs { artist: Id::from_raw(id), question, names, songs })
            })
            .collect()
    }
}

/// `+`: a song's few links, not every link of the source.
const WITH_SONGS_AT: &str = "
    SELECT * FROM (
        SELECT a.id, 'artist-page:' || a.uuid AS question,
               (SELECT json_group_array(n.text) FROM artist_alias n
                 WHERE n.artist_id = a.id AND n.kind IN ('name', 'credited_as')) AS names,
               (SELECT json_group_array(s.external_id) FROM (
                  SELECT l.external_id FROM artist_credit_part p
                    JOIN recording r ON r.credit_id = p.credit_id
                    JOIN source_link l ON l.recording_id = r.id
                     AND +l.source = ?1 AND l.kind = 'track' AND l.state = 'linked'
                   WHERE p.artist_id = a.id
                   ORDER BY l.method = 'isrc' DESC, l.id LIMIT 3) s) AS songs
          FROM artist a
         WHERE a.mbid IS NULL AND a.hidden = 0
           AND NOT EXISTS (SELECT 1 FROM source_link m WHERE m.artist_id = a.id AND m.source = 'musicbrainz'
                              AND m.state = 'linked' AND m.method <> 'text')
           AND NOT EXISTS (SELECT 1 FROM lookup_cache c WHERE c.source = 'musicbrainz'
                              AND c.query_key = 'artist-page:' || a.uuid AND c.outcome = 'not_found' AND c.check_again_at > ?2)
         ORDER BY a.id)
     WHERE songs <> '[]' LIMIT ?3";

impl WriteTx {
    /// A firm link names the artist at `source`: one that was a guess (by name, or from the listens) goes with
    /// what it said and showed.
    pub async fn drop_artist_guess(&mut self, artist: Id<Artist>, source: Source) -> Result<()> {
        let (id, now) = (artist.raw(), self.now().0);
        let guesses = sqlx::query(
            "DELETE FROM source_link WHERE artist_id = ? AND source = ? AND method = 'text' AND state = 'linked'",
        )
        .bind(id)
        .bind(source.as_str())
        .execute(self.conn())
        .await?
        .rows_affected();
        if guesses == 0 {
            return Ok(());
        }
        sqlx::query(
            "UPDATE claim SET superseded_at = ? WHERE artist_id = ? AND source = ? AND record_id IS NOT NULL
               AND superseded_at IS NULL",
        )
        .bind(now)
        .bind(id)
        .bind(source.as_str())
        .execute(self.conn())
        .await?;
        self.drop_derived(EntityKind::Artist, id, source).await?;
        self.touch_claimed(EntityKind::Artist, id).await
    }
}

impl Store {
    /// Artists MusicBrainz isn't linked to, with the id their listens came with: the listens name them alone,
    /// by the name they have here, all with one id, and no other artist here has it. (Of 1,132 artists known
    /// anyway, that id was right for 1,123; the others were namesakes. So it is a guess: it brings what
    /// MusicBrainz says of them, and joins nobody.)
    pub async fn artists_heard_as(&self) -> Result<Vec<(Id<Artist>, String)>> {
        let rows: Vec<HeardAs> = sqlx::query_as(
            "SELECT DISTINCT a.id, n.text, l.artist, json_extract(l.artist_mbids, '$[0]')
             FROM listen_link k
             JOIN listen l ON l.messy_key = k.messy_key AND l.user_id = k.user_id
             JOIN recording c ON c.id = k.recording_id
             JOIN artist_credit_part p ON p.credit_id = c.credit_id
             JOIN artist a ON a.id = p.artist_id AND a.hidden = 0
             JOIN artist_alias n ON n.artist_id = a.id AND n.kind IN ('name', 'credited_as')
             WHERE json_array_length(l.artist_mbids) = 1
               AND (SELECT count(*) FROM artist_credit_part q WHERE q.credit_id = c.credit_id) = 1
               AND NOT EXISTS (SELECT 1 FROM source_link s WHERE s.artist_id = a.id AND s.source = 'musicbrainz')",
        )
        .fetch_all(self.reader())
        .await?;
        let mut ids: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
        for (artist, name, heard, id) in rows {
            if NameKey::artist(&name) == NameKey::artist(&heard) {
                ids.entry(artist).or_default().insert(id);
            }
        }
        let mut whose: HashMap<String, Vec<i64>> = HashMap::new();
        for (artist, ids) in ids {
            if let (Some(id), 1) = (ids.first(), ids.len()) {
                whose.entry(id.clone()).or_default().push(artist);
            }
        }
        let taken: Vec<String> = sqlx::query_scalar(
            "SELECT external_id FROM source_link WHERE source = 'musicbrainz' AND kind = 'artist' AND state = 'linked'",
        )
        .fetch_all(self.reader())
        .await?;
        for id in taken {
            whose.remove(&id);
        }
        let mut out: Vec<(Id<Artist>, String)> = whose
            .into_iter()
            .filter_map(|(id, artists)| (artists.len() == 1).then(|| (Id::from_raw(artists[0]), id)))
            .collect();
        out.sort_unstable_by_key(|(a, _)| a.raw());
        Ok(out)
    }

    /// Visible artists with an album of their own, no picture, and no link to MusicBrainz or Wikidata;
    /// nor an item a person refused for them. Without an album nothing could tell them from a
    /// namesake, so they aren't asked about.
    pub async fn artists_to_find(&self) -> Result<Vec<ArtistToFind>> {
        let rows = sqlx::query!(
            r#"SELECT a.id AS "id!: i64", n.text AS "name!: String", t.text AS "album!: String"
               FROM artist a
               JOIN artist_alias n ON n.artist_id = a.id AND n.is_primary = 1
               JOIN artist_credit_part p ON p.artist_id = a.id AND p.position = 0
               JOIN release r ON r.credit_id = p.credit_id AND r.hidden = 0
               JOIN release_alias t ON t.release_id = r.id AND t.is_primary = 1
               WHERE a.hidden = 0
                 AND NOT EXISTS (SELECT 1 FROM artist_image i WHERE i.artist_id = a.id)
                 AND NOT EXISTS (SELECT 1 FROM source_link l WHERE l.artist_id = a.id
                                   AND (l.source = 'wikidata' OR (l.source = 'musicbrainz' AND l.state = 'linked')))
               GROUP BY a.id, t.text
               ORDER BY a.id, t.text"#
        )
        .fetch_all(self.reader())
        .await?;
        let mut out: Vec<ArtistToFind> = Vec::new();
        for r in rows {
            let artist = Id::from_raw(r.id);
            match out.last_mut().filter(|a| a.artist == artist) {
                Some(a) => a.albums.push(r.album),
                None => out.push(ArtistToFind { artist, name: r.name, albums: vec![r.album] }),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::id::Mbid;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    use chorus_domain::time::UnixMs;

    use crate::testutil::{add_file, file, scrobbler, store};

    const ONE: &str = "9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6";
    const OTHER: &str = "22222222-2222-4222-8222-222222222222";

    #[tokio::test]
    async fn an_artist_is_who_their_listens_say_only_when_all_agree() {
        let (store, _dir) = store().await;
        let (song, _) = add_file(&store, &file("Burial/Untrue/1.opus", "Archangel", 1, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let (me, client) = scrobbler(&mut tx).await;
        tx.commit().await.unwrap();
        let hear = async |at: i64, artist: &str, ids: &[&str]| {
            let mut text = ListenText::new(artist, &format!("Archangel {at}"), None).unwrap();
            text.artist_mbids = ids.iter().map(|i| Mbid::parse(i).unwrap()).collect();
            let at = UnixMs(1_700_000_000_000 + at * 600_000);
            let listen =
                NewListen { user: me, at, text, origin: ListenOrigin::External { client }, recording: Some(song) };
            let mut tx = store.write().await.unwrap();
            tx.insert_listen(&listen, None, None).await.unwrap();
            tx.commit().await.unwrap();
        };
        hear(1, "Burial", &[]).await;
        hear(2, "Burial & Four Tet", &[OTHER]).await;
        hear(3, "Burial", &[OTHER, ONE]).await;
        assert_eq!(store.artists_heard_as().await.unwrap(), [], "no id, another name, two of them");
        hear(4, "BURIAL", &[ONE]).await;
        let found = store.artists_heard_as().await.unwrap();
        assert_eq!(found.iter().map(|(_, id)| id.as_str()).collect::<Vec<_>>(), [ONE]);
        hear(5, "Burial", &[OTHER]).await;
        assert_eq!(store.artists_heard_as().await.unwrap(), [], "two namesakes");
    }
}
