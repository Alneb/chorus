//! The most played artists with those of their family counted in [G-228] (IDENTITY.md §5): the bands one person
//! plays in, and the people on their own. Computed from the kept MusicBrainz records, never stored.

use std::collections::{BTreeMap, HashMap, HashSet};

use chorus_domain::id::UserId;

use crate::heard::{Counted, ids, joined};
use crate::{ArtistRow, Heard, HeardOrder, HeardQuery, Result, Store};

/// An artist, and those of their family the user played too: their names, the most played first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardFamily {
    pub heard: Heard<ArtistRow>,
    pub with: Vec<String>,
}

#[derive(sqlx::FromRow)]
struct Played {
    id: i64,
    name: String,
    mbid: Option<String>,
}

/// Who counts with whom: `(artist, head)`. The most played artist not yet in a family heads one, and only those
/// related to the head itself join it: through everybody's relations half a library would be one family.
fn gather(played: &[Played], related: &[(String, String)]) -> Vec<(i64, i64)> {
    let mut near: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (a, b) in related {
        near.entry(a).or_default().insert(b);
        near.entry(b).or_default().insert(a);
    }
    let mut heads: BTreeMap<i64, i64> = BTreeMap::new();
    for head in played {
        if heads.contains_key(&head.id) {
            continue;
        }
        heads.insert(head.id, head.id);
        let Some(family) = head.mbid.as_deref().and_then(|m| near.get(m)) else { continue };
        for other in played.iter().filter(|p| p.mbid.as_deref().is_some_and(|m| family.contains(m))) {
            heads.entry(other.id).or_insert(head.id);
        }
    }
    heads.into_iter().collect()
}

impl Store {
    /// [`Store::heard_artists`] by family. A song that credits two of one family counts once.
    pub async fn heard_families(&self, user: UserId, q: HeardQuery) -> Result<Vec<HeardFamily>> {
        // The most played first, whatever the order asked for: a family's head doesn't change with it.
        let played: Vec<Played> = sqlx::query_as(
            "SELECT a.id, al.text AS name, a.mbid
             FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
             JOIN recording c ON c.id = k.recording_id JOIN artist_credit_part p ON p.credit_id = c.credit_id
             JOIN artist a ON a.id = p.artist_id AND a.hidden = 0
             JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
             WHERE l.user_id = ?1 AND l.listened_at >= ?2 AND l.listened_at <= ?3
             GROUP BY a.id ORDER BY count(*) DESC, a.id",
        )
        .bind(user.raw())
        .bind(q.since.0)
        .bind(q.until.0)
        .fetch_all(self.reader())
        .await?;
        let known: Vec<&str> = played.iter().filter_map(|p| p.mbid.as_deref()).collect();
        let heads = gather(&played, &self.related_among(&known).await?);

        let map = serde_json::Value::from(heads.iter().map(|(a, h)| vec![*a, *h]).collect::<Vec<_>>()).to_string();
        let counted: Vec<(i64, i64, i64)> = sqlx::query_as(
            "WITH family(artist, head) AS MATERIALIZED (SELECT value ->> 0, value ->> 1 FROM json_each(?7))
             SELECT f.head, count(DISTINCT l.id), max(l.listened_at)
             FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
             JOIN recording c ON c.id = k.recording_id JOIN artist_credit_part p ON p.credit_id = c.credit_id
             JOIN family f ON f.artist = p.artist_id
             WHERE l.user_id = ?1 AND l.listened_at >= ?2 AND l.listened_at <= ?3
             GROUP BY 1 ORDER BY CASE WHEN ?4 THEN count(DISTINCT l.id) END DESC, 3 DESC, 1
             LIMIT ?5 OFFSET ?6",
        )
        .bind(user.raw())
        .bind(q.since.0)
        .bind(q.until.0)
        .bind(q.order == HeardOrder::Most)
        .bind(i64::from(q.limit))
        .bind(i64::from(q.offset))
        .bind(map)
        .fetch_all(self.reader())
        .await?;
        let counted: Vec<Counted> = counted.into_iter().map(|(id, plays, last)| Counted { id, plays, last }).collect();

        let heads: HashMap<i64, i64> = heads.into_iter().collect();
        let mut with: HashMap<i64, Vec<String>> = HashMap::new();
        for p in played {
            match heads.get(&p.id) {
                Some(head) if *head != p.id => with.entry(*head).or_default().push(p.name),
                _ => {}
            }
        }
        let rows = self.artist_rows(&ids(&counted)).await?;
        let family = |heard: Heard<ArtistRow>| {
            let with = with.remove(&heard.item.id.raw()).unwrap_or_default();
            HeardFamily { heard, with }
        };
        Ok(joined(&counted, rows, |a| a.id.raw()).into_iter().map(family).collect())
    }

    /// Those of `artists` (MusicBrainz ids) that share a member or a band, or are one another's.
    async fn related_among(&self, artists: &[&str]) -> Result<Vec<(String, String)>> {
        let list = serde_json::Value::from(artists.to_vec()).to_string();
        let found = sqlx::query_as(
            "WITH me(ext, id) AS MATERIALIZED (
                 SELECT r.external_id, r.id FROM json_each(?1) j CROSS JOIN source_record r
                 ON r.external_id = j.value AND r.kind = 'artist' AND r.source = 'musicbrainz')
             SELECT a.ext, b.ext FROM me a
             JOIN artist_edge x ON x.record_id = a.id AND x.relation IN ('member', 'member_of')
             JOIN artist_edge y ON y.to_mbid = x.to_mbid AND y.relation = x.relation AND y.record_id > x.record_id
             JOIN me b ON b.id = y.record_id
             UNION
             SELECT a.ext, e.to_mbid FROM me a
             JOIN artist_edge e ON e.record_id = a.id AND e.relation IN ('member', 'member_of')
             WHERE e.to_mbid IN (SELECT value FROM json_each(?1))",
        )
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    use chorus_domain::time::UnixMs;
    use chorus_metadata::lookup::{Record, Related, RelatedRecord};
    use chorus_metadata::model::{RecordKind, RecordRef, Share, Source};

    use super::*;
    use crate::artist_graph::tests::{ACTRESS, BURIAL, KODE9, says};
    use crate::testutil::{add_file, artist, file, scrobbler, store};

    fn played(id: i64, name: &str) -> Played {
        Played { id, name: name.into(), mbid: Some(name.into()) }
    }

    #[test]
    fn a_family_is_who_is_related_to_its_most_played_artist() {
        let all =
            [played(1, "Extremoduro"), played(2, "Platero"), played(3, "Robe"), played(4, "Fito"), played(5, "Dover")];
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let related = [pair("Robe", "Extremoduro"), pair("Fito", "Platero"), pair("Fito", "Robe")];
        // Fito is Platero's, not Extremoduro's through Robe.
        assert_eq!(gather(&all, &related), [(1, 1), (2, 2), (3, 1), (4, 2), (5, 5)]);
        assert_eq!(gather(&all[..1], &[]), [(1, 1)]);
    }

    /// Two bands of one person count together, a song of both once; the third band stays on its own.
    #[tokio::test]
    async fn listens_are_counted_by_family() {
        let (store, _dir) = store().await;
        let bands = [("Burial", BURIAL), ("Kode9", KODE9), ("Actress", ACTRESS)];
        let mut songs = Vec::new();
        for (n, credit) in [vec![0], vec![1], vec![2], vec![0, 1]].into_iter().enumerate() {
            let n = u32::try_from(n).unwrap() + 1;
            let mut song = file(&format!("Sync/{n}.opus"), &format!("Song {n}"), n, Codec::Opus);
            song.tags.album = format!("Album {n}");
            song.tags.artists = credit.iter().map(|b: &usize| artist(bands[*b].0)).collect();
            song.tags.album_artists = vec![artist(bands[credit[0]].0)];
            if let [first, _] = song.tags.artists.as_mut_slice() {
                first.join = " & ".into();
            }
            let (_, track) = add_file(&store, &song).await;
            songs.push(store.recording_of_track(track).await.unwrap().unwrap());
        }
        let mut tx = store.write().await.unwrap();
        for (name, mbid) in bands {
            let sql = "UPDATE artist SET mbid = ? WHERE id = (SELECT artist_id FROM artist_alias WHERE text = ? AND is_primary = 1)";
            sqlx::query(sql).bind(mbid).bind(name).execute(tx.conn()).await.unwrap();
        }
        for (_, band) in &bands[..2] {
            let member = RelatedRecord {
                relation: Related::Member,
                reference: RecordRef::new(
                    Source::MusicBrainz,
                    RecordKind::Artist,
                    "44444444-4444-4444-8444-444444444444",
                )
                .unwrap(),
                name: "Efrim".into(),
                credited_as: None,
                share: Share::of(1, 1),
            };
            let reference = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, *band).unwrap();
            let record = Record { reference, related: vec![member], ..says(Source::MusicBrainz, &[]) };
            tx.put_record(&record).await.unwrap();
        }
        let (user, client) = scrobbler(&mut tx).await;
        for (at, song) in [0, 0, 1, 2, 2, 2, 3].into_iter().enumerate() {
            let listen = NewListen {
                user,
                at: UnixMs(1_700_000_000_000 + i64::try_from(at).unwrap() * 600_000),
                text: ListenText::new("Somebody", &format!("Song {song}"), None).unwrap(),
                origin: ListenOrigin::External { client },
                recording: Some(songs[song]),
            };
            tx.insert_listen(&listen, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();

        let q = HeardQuery {
            order: HeardOrder::Most,
            since: UnixMs(0),
            until: UnixMs(i64::MAX),
            owned: None,
            limit: 10,
            offset: 0,
        };
        let told: Vec<_> = store
            .heard_families(user, q)
            .await
            .unwrap()
            .into_iter()
            .map(|f| (f.heard.item.name, f.heard.plays, f.with))
            .collect();
        assert_eq!(told, [("Burial".to_owned(), 4, vec!["Kode9".to_owned()]), ("Actress".to_owned(), 3, vec![])]);

        let year = crate::RecapQuery { year: 2023, month: None, utc_offset_minutes: 0, most: 1, families: true };
        let told = store.recap(user, year).await.unwrap().artists;
        assert_eq!((told[0].heard.plays, told[0].with.as_slice()), (4, ["Kode9".to_owned()].as_slice()));
    }
}
