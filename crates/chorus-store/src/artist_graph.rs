//! Who is near whom, in MusicBrainz ids; who a user listens to is
//! in `artist_taste.rs`.
//!
//! **`artist_edge`** is an index of the artist records kept from the sources (`source_record`): an
//! artist's bands and members (MusicBrainz), the artists the same people play (ListenBrainz, Last.fm, YouTube
//! Music), those credited on the same songs (the catalogue).
//! Written with the record ([`WriteTx::put_record`]), gone with it. Keyed by the source's id, not by
//! our artist: most neighbours aren't in the library, and a merge or a corrected link changes
//! nothing here.

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, Uid};
use chorus_domain::key::NameKey;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::{Record, Related};
use chorus_metadata::model::{RecordKind, Source};

use crate::{Result, Store, StoreError, WriteTx};

/// Listens, of everybody here together, that make an artist worth asking about.
const ENOUGH_LISTENS: i64 = 5;

/// One neighbour of an artist, as one source states it.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtistEdge {
    pub from: Mbid<Artist>,
    pub to: Mbid<Artist>,
    /// The neighbour's name in the source.
    pub name: String,
    pub relation: Related,
    pub source: Source,
    /// 1 for a plain statement or the list's nearest, less for the others.
    pub share: f64,
}

/// An artist with people in common with another: two bands one person plays in, or two people of one band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedMembers {
    pub artist: Mbid<Artist>,
    /// The people (or the bands) they share, by name.
    pub through: Vec<String>,
}

/// An artist of the library with a MusicBrainz id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownArtist {
    pub uid: Uid<Artist>,
    pub name: String,
}

pub(crate) fn mbid(table: &'static str, value: &str) -> Result<Mbid<Artist>> {
    Mbid::parse(value).map_err(|_| StoreError::Corrupt { table, column: "mbid", value: value.to_owned() })
}

fn list(ids: &[Mbid<Artist>]) -> String {
    serde_json::Value::from(ids.iter().map(ToString::to_string).collect::<Vec<_>>()).to_string()
}

impl WriteTx {
    /// Replace the edges a kept artist record states. Neighbours without a MusicBrainz id, and the
    /// artist itself, are left out.
    pub(crate) async fn put_edges(&mut self, row: i64, record: &Record) -> Result<()> {
        if record.reference.kind != RecordKind::Artist {
            return Ok(());
        }
        sqlx::query!("DELETE FROM artist_edge WHERE record_id = ?", row).execute(self.conn()).await?;
        for r in &record.related {
            let to = r.reference.external_id();
            let near =
                matches!(r.relation, Related::Member | Related::MemberOf | Related::Similar | Related::SharedSongs);
            if !near || Mbid::<Artist>::parse(to).is_err() || to == record.reference.external_id() {
                continue;
            }
            let (relation, name, share) = (r.relation.as_str(), r.name.trim(), r.share.get());
            // A person is in a band twice when they left and came back.
            sqlx::query!(
                "INSERT OR IGNORE INTO artist_edge (record_id, relation, to_mbid, name, share) VALUES (?, ?, ?, ?, ?)",
                row,
                relation,
                to,
                name,
                share
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }
}

/// An artist of the library as its row says.
fn known(id: &str, uid: String, name: String) -> Result<(Mbid<Artist>, KnownArtist)> {
    Ok((mbid("artist", id)?, KnownArtist { uid: crate::browse::uid_of("artist", uid)?, name }))
}

impl Store {
    /// The neighbours of these artists, each source's nearest first. `CROSS JOIN` keeps the asked
    /// ids outermost: left to itself SQLite walked every artist record of these sources and
    /// scanned the list for each (a slow statement on the Discover home; 3.1 ms → 0.2 ms on 200k
    /// records).
    pub async fn artist_edges(&self, from: &[Mbid<Artist>]) -> Result<Vec<ArtistEdge>> {
        let from = list(from);
        sqlx::query!(
            r#"SELECT r.external_id AS "from!: String", r.source AS "source!: String", e.relation AS "relation!: String",
                      e.to_mbid AS "to!: String", e.name AS "name!: String", e.share AS "share!: f64"
               FROM json_each(?) j CROSS JOIN source_record r ON r.external_id = j.value AND r.kind = 'artist'
                 AND r.source IN ('musicbrainz', 'listenbrainz', 'catalogue', 'lastfm', 'ytmusic')
               JOIN artist_edge e ON e.record_id = r.id
               ORDER BY r.id, e.share DESC, e.to_mbid"#,
            from
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| {
            let bad = |column, value: &str| StoreError::Corrupt { table: "artist_edge", column, value: value.to_owned() };
            Ok(ArtistEdge {
                from: mbid("source_record", &r.from)?,
                to: mbid("artist_edge", &r.to)?,
                name: r.name,
                relation: Related::parse(&r.relation).ok_or_else(|| bad("relation", &r.relation))?,
                source: Source::parse(&r.source).ok_or_else(|| bad("source", &r.source))?,
                share: r.share,
            })
        })
        .collect()
    }

    /// The artists whose MusicBrainz record names a member, or a band, that this one's names too; those
    /// with most in common first. Only artists whose record is kept (the library's, and those listened
    /// to): the family of a band is computed, never stored (IDENTITY.md §5).
    pub async fn shared_members(&self, of: Mbid<Artist>) -> Result<Vec<SharedMembers>> {
        let id = of.to_string();
        let rows = sqlx::query!(
            r#"SELECT o.external_id AS "other!: String", theirs.name AS "through!: String"
               FROM source_record me
               JOIN artist_edge mine ON mine.record_id = me.id AND mine.relation IN ('member','member_of')
               JOIN artist_edge theirs ON theirs.to_mbid = mine.to_mbid AND theirs.relation IN ('member','member_of')
                 AND theirs.relation = mine.relation AND theirs.record_id <> mine.record_id
               JOIN source_record o ON o.id = theirs.record_id AND o.source = 'musicbrainz' AND o.kind = 'artist'
               WHERE me.source = 'musicbrainz' AND me.kind = 'artist' AND me.external_id = ?
               ORDER BY o.external_id, theirs.name"#,
            id
        )
        .fetch_all(self.reader())
        .await?;
        let mut found: Vec<SharedMembers> = Vec::new();
        for r in rows {
            let artist = mbid("source_record", &r.other)?;
            match found.last_mut().filter(|f| f.artist == artist) {
                Some(f) => f.through.push(r.through),
                None => found.push(SharedMembers { artist, through: vec![r.through] }),
            }
        }
        found.sort_by_key(|f| std::cmp::Reverse(f.through.len()));
        Ok(found)
    }

    /// The visible artists of the library with these ids.
    pub async fn known_artists(&self, ids: &[Mbid<Artist>]) -> Result<HashMap<Mbid<Artist>, KnownArtist>> {
        let ids = list(ids);
        sqlx::query!(
            r#"SELECT a.mbid AS "mbid!: String", a.uuid AS "uid!: String", al.text AS "name!: String"
               FROM json_each(?) j JOIN artist a ON a.mbid = j.value AND a.hidden = 0 AND a.owned = 1
               JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1"#,
            ids
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| known(&r.mbid, r.uid, r.name))
        .collect()
    }

    /// The library's visible artists whose kept records name this one as a neighbour, the nearest first:
    /// [`Store::artist_edges`] read backwards, for an artist nobody here has.
    pub async fn ours_near(&self, to: Mbid<Artist>, most: u32) -> Result<Vec<(Mbid<Artist>, KnownArtist)>> {
        let to = to.to_string();
        sqlx::query!(
            r#"SELECT a.mbid AS "mbid!: String", a.uuid AS "uid!: String", al.text AS "name!: String"
               FROM artist_edge e JOIN source_record r ON r.id = e.record_id AND r.kind = 'artist'
                 AND r.source IN ('musicbrainz', 'listenbrainz', 'catalogue', 'lastfm', 'ytmusic')
               JOIN artist a ON a.mbid = r.external_id AND a.hidden = 0 AND a.owned = 1
               JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE e.to_mbid = ? GROUP BY a.id ORDER BY MAX(e.share) DESC, al.text LIMIT ?"#,
            to,
            most
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| known(&r.mbid, r.uid, r.name))
        .collect()
    }

    /// The one neighbour of this name in the kept records; none when two artists share it.
    pub async fn neighbour_named(&self, name: &str) -> Result<Option<Mbid<Artist>>> {
        let name = name.trim();
        let found = sqlx::query_scalar!(
            r#"SELECT DISTINCT to_mbid AS "to!: String" FROM artist_edge WHERE name = ? COLLATE NOCASE LIMIT 2"#,
            name
        )
        .fetch_all(self.reader())
        .await?;
        let [one] = found.as_slice() else { return Ok(None) };
        mbid("artist_edge", one).map(Some)
    }

    /// The name of the artist with this id, when it leads to nobody else: the library has no other artist of that
    /// name, and no source a neighbour. Only for the library's artists.
    pub async fn sure_name(&self, of: Mbid<Artist>) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT al.text FROM artist a JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
              WHERE a.mbid = ?1 AND a.hidden = 0
                AND NOT EXISTS (SELECT 1 FROM artist_alias o WHERE o.key = al.key AND o.artist_id <> a.id)
                AND NOT EXISTS (SELECT 1 FROM artist_edge e WHERE e.name = al.text COLLATE NOCASE AND e.to_mbid <> ?1)",
        )
        .bind(of.to_string())
        .fetch_optional(self.reader())
        .await?)
    }

    /// Who the artists of these names are here, by the library's artists and the neighbours the sources name: every
    /// MusicBrainz id a name has, and `None` for an artist without one. By the place in `names`.
    pub async fn artists_called(&self, names: &[&str]) -> Result<Vec<Vec<Option<Mbid<Artist>>>>> {
        let asked: Vec<(&str, String)> = names.iter().map(|n| (*n, NameKey::artist(n).as_str().to_owned())).collect();
        let asked = serde_json::to_string(&asked).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        // What Last.fm and YouTube Music say was itself told apart by this.
        let rows: Vec<(i64, Option<String>)> = sqlx::query_as(
            "SELECT j.key, a.mbid FROM json_each(?1) j CROSS JOIN artist_alias al ON al.key = j.value ->> 1
               JOIN artist a ON a.id = al.artist_id AND a.hidden = 0
             UNION
             SELECT j.key, e.to_mbid FROM json_each(?1) j CROSS JOIN artist_edge e ON e.name = j.value ->> 0 COLLATE NOCASE
               JOIN source_record r ON r.id = e.record_id AND r.source IN ('musicbrainz', 'listenbrainz', 'catalogue')",
        )
        .bind(asked)
        .fetch_all(self.reader())
        .await?;
        let mut found = vec![Vec::new(); names.len()];
        for (place, id) in rows {
            let id = id.map(|m| mbid("artist", &m)).transpose()?;
            if let Some(those) = usize::try_from(place).ok().and_then(|p| found.get_mut(p)) {
                those.push(id);
            }
        }
        Ok(found)
    }

    /// The MusicBrainz id of an artist of ours, when it has one.
    pub async fn artist_mbid(&self, artist: chorus_domain::id::ArtistId) -> Result<Option<Mbid<Artist>>> {
        let id = artist.raw();
        let found = sqlx::query_scalar!("SELECT mbid FROM artist WHERE id = ?", id)
            .fetch_optional(self.reader())
            .await?
            .flatten();
        found.map(|m| mbid("artist", &m)).transpose()
    }

    /// The library's visible artists and those anybody here listened to [`ENOUGH_LISTENS`] times (owner,
    /// 2026-12-13), whose record at `source` is missing or older than `stale`; those never asked about
    /// first, then by id, so that the order of the questions says nothing about who is played most.
    pub async fn artists_to_relate(&self, source: Source, stale: UnixMs, limit: u32) -> Result<Vec<Mbid<Artist>>> {
        let source = source.as_str();
        let due = sqlx::query_scalar!(
            r#"WITH wanted(mbid) AS (
                   SELECT mbid FROM artist WHERE mbid IS NOT NULL AND hidden = 0 AND owned = 1
                   UNION
                   SELECT ids ->> 0 FROM (SELECT artist_mbids AS ids, count(*) AS n FROM listen
                                          WHERE artist_mbids <> '[]' GROUP BY artist_mbids)
                   GROUP BY 1 HAVING sum(n) >= ?3
               )
               SELECT w.mbid AS "mbid!: String" FROM wanted w
               LEFT JOIN source_record r ON r.source = ?1 AND r.kind = 'artist' AND r.external_id = w.mbid
               WHERE w.mbid IS NOT NULL AND (r.id IS NULL OR r.fetched_at < ?2)
               ORDER BY r.fetched_at IS NOT NULL, w.mbid"#,
            source,
            stale.0,
            ENOUGH_LISTENS
        )
        .fetch_all(self.reader())
        .await?;
        // What a client submitted is kept as it came: ids that aren't are no artist.
        Ok(due.iter().filter_map(|m| Mbid::parse(m).ok()).take(limit as usize).collect())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use chorus_metadata::lookup::RelatedRecord;
    use chorus_metadata::model::{Facts, RecordRef, Share};

    use super::*;
    use crate::testutil::store;

    pub(crate) const BURIAL: &str = "11111111-1111-4111-8111-111111111111";
    pub(crate) const KODE9: &str = "22222222-2222-4222-8222-222222222222";
    pub(crate) const ACTRESS: &str = "33333333-3333-4333-8333-333333333333";

    pub(crate) fn id(s: &str) -> Mbid<Artist> {
        Mbid::parse(s).unwrap()
    }

    pub(crate) fn says(source: Source, near: &[(&str, u32)]) -> Record {
        let related = |(to, score): &(&str, u32)| RelatedRecord {
            relation: Related::Similar,
            reference: RecordRef::new(Source::MusicBrainz, RecordKind::Artist, *to).unwrap(),
            name: format!("artist {to}"),
            credited_as: None,
            share: Share::of(*score, 100),
        };
        Record {
            reference: RecordRef::new(source, RecordKind::Artist, BURIAL).unwrap(),
            facts: Facts::default(),
            tracks: vec![],
            stated: vec![],
            related: near.iter().map(related).collect(),
            payload: "[]".into(),
        }
    }

    #[tokio::test]
    async fn a_newer_record_replaces_its_edges_and_no_others() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        tx.put_record(&says(Source::ListenBrainz, &[(ACTRESS, 30), (KODE9, 100), (BURIAL, 90), ("not an id", 80)]))
            .await
            .unwrap();
        tx.put_record(&says(Source::MusicBrainz, &[(KODE9, 100)])).await.unwrap();
        tx.commit().await.unwrap();
        let edges = store.artist_edges(&[id(BURIAL)]).await.unwrap();
        let lb: Vec<_> = edges.iter().filter(|e| e.source == Source::ListenBrainz).map(|e| (e.to, e.share)).collect();
        assert_eq!(lb, [(id(KODE9), 1.0), (id(ACTRESS), 0.3)], "itself and what has no id are left out");
        assert_eq!(edges.len(), 3);
        let mut tx = store.write().await.unwrap();
        tx.put_record(&says(Source::ListenBrainz, &[(ACTRESS, 100)])).await.unwrap();
        tx.commit().await.unwrap();
        let edges = store.artist_edges(&[id(BURIAL)]).await.unwrap();
        assert_eq!(edges.len(), 2, "{edges:?}");
    }

    /// Two bands of one person are a family; what the same people listen to isn't.
    #[tokio::test]
    async fn bands_that_share_a_person_are_found_through_them() {
        let (store, _dir) = store().await;
        let person = "44444444-4444-4444-8444-444444444444";
        let band = |id: &str, relation| Record {
            reference: RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id).unwrap(),
            related: vec![RelatedRecord {
                relation,
                reference: RecordRef::new(Source::MusicBrainz, RecordKind::Artist, person).unwrap(),
                name: "Efrim".into(),
                credited_as: None,
                share: Share::of(1, 1),
            }],
            ..says(Source::MusicBrainz, &[])
        };
        let mut tx = store.write().await.unwrap();
        tx.put_record(&band(BURIAL, Related::Member)).await.unwrap();
        tx.put_record(&band(KODE9, Related::Member)).await.unwrap();
        tx.put_record(&band(ACTRESS, Related::MemberOf)).await.unwrap();
        tx.commit().await.unwrap();
        let family = store.shared_members(id(BURIAL)).await.unwrap();
        assert_eq!(family, [SharedMembers { artist: id(KODE9), through: vec!["Efrim".into()] }]);
        assert_eq!(store.shared_members(id(ACTRESS)).await.unwrap(), [], "a band of that name is no person");
    }
}
