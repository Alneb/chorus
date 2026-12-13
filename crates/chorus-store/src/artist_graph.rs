//! Who is near whom, and who a user listens to, both in MusicBrainz ids (docs/REFACTOR-discovery-unified.md §4).
//!
//! * **`artist_edge`**: an index of the artist records kept from the sources (`source_record`): an
//!   artist's bands and members (MusicBrainz), the artists the same people play (ListenBrainz).
//!   Written with the record ([`WriteTx::put_record`]), gone with it. Keyed by the source's id, not by
//!   our artist: most neighbours aren't in the library, and a merge or a corrected link changes
//!   nothing here.
//! * **What a user listens to** ([`Store::artists_heard`]): the artist of the recording a listen is
//!   linked to (a person may have corrected it), else the one the listen names itself. So artists the
//!   library doesn't have count too.

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, Uid, UserId};
use chorus_domain::rating::ExclusionScope;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::{Record, Related};
use chorus_metadata::model::{RecordKind, Source};

use crate::{Result, Store, StoreError, WriteTx};

/// The length of the periods [`Store::artists_heard`] counts in: fine enough for a taste that fades
/// over a year, coarse enough to stay one row per artist and season.
pub const HEARD_PERIOD_MS: i64 = 90 * 86_400_000;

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

/// How often a user played an artist in one period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistHeard {
    pub artist: Mbid<Artist>,
    /// Periods of [`HEARD_PERIOD_MS`] ago; 0 is the current one.
    pub periods_ago: u32,
    pub listens: u32,
}

/// What a user said about an artist of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistMarks {
    pub artist: Mbid<Artist>,
    pub loved_songs: u32,
    pub stars: Option<u8>,
    pub starred: bool,
    /// Left out of recommendations.
    pub excluded: bool,
}

/// An artist of the library with a MusicBrainz id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownArtist {
    pub uid: Uid<Artist>,
    pub name: String,
}

fn mbid(table: &'static str, value: &str) -> Result<Mbid<Artist>> {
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
            let near = matches!(r.relation, Related::Member | Related::MemberOf | Related::Similar);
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

    /// Remember, or forget, that the user doesn't want this artist suggested.
    pub async fn dismiss_artist(&mut self, user: UserId, artist: Mbid<Artist>, on: bool) -> Result<bool> {
        let (user, artist, now) = (user.raw(), artist.to_string(), self.now().0);
        let done = if on {
            sqlx::query!(
                "INSERT OR IGNORE INTO dismissed_artist (user_id, mbid, dismissed_at) VALUES (?, ?, ?)",
                user,
                artist,
                now
            )
            .execute(self.conn())
            .await?
        } else {
            sqlx::query!("DELETE FROM dismissed_artist WHERE user_id = ? AND mbid = ?", user, artist)
                .execute(self.conn())
                .await?
        };
        Ok(done.rows_affected() > 0)
    }
}

impl Store {
    /// The neighbours of these artists, each source's nearest first.
    pub async fn artist_edges(&self, from: &[Mbid<Artist>]) -> Result<Vec<ArtistEdge>> {
        let from = list(from);
        sqlx::query!(
            r#"SELECT r.external_id AS "from!: String", r.source AS "source!: String", e.relation AS "relation!: String",
                      e.to_mbid AS "to!: String", e.name AS "name!: String", e.share AS "share!: f64"
               FROM json_each(?) j JOIN source_record r ON r.external_id = j.value AND r.kind = 'artist'
                 AND r.source IN ('musicbrainz', 'listenbrainz')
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

    /// The visible artists of the library with these ids.
    pub async fn known_artists(&self, ids: &[Mbid<Artist>]) -> Result<HashMap<Mbid<Artist>, KnownArtist>> {
        let ids = list(ids);
        sqlx::query!(
            r#"SELECT a.mbid AS "mbid!: String", a.uuid AS "uid!: String", al.text AS "name!: String"
               FROM json_each(?) j JOIN artist a ON a.mbid = j.value AND a.hidden = 0
               JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1"#,
            ids
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| {
            Ok((mbid("artist", &r.mbid)?, KnownArtist { uid: crate::browse::uid_of("artist", r.uid)?, name: r.name }))
        })
        .collect()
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
                   SELECT mbid FROM artist WHERE mbid IS NOT NULL AND hidden = 0
                   UNION
                   SELECT artist_mbids ->> 0 FROM listen WHERE artist_mbids <> '[]'
                   GROUP BY artist_mbids ->> 0 HAVING count(*) >= ?3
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

    /// How often the user played each artist, by period (module docs). A listen counts for the
    /// first artist it credits.
    pub async fn artists_heard(&self, user: UserId, now: UnixMs) -> Result<Vec<ArtistHeard>> {
        let user = user.raw();
        let rows = sqlx::query!(
            r#"SELECT coalesce(a.mbid, l.artist_mbids ->> 0) AS "mbid: String",
                      max(0, ?2 - l.listened_at) / ?3 AS "ago!: i64", count(*) AS "listens!: i64"
               FROM listen l
               LEFT JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               LEFT JOIN recording c ON c.id = k.recording_id
               LEFT JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
               LEFT JOIN artist a ON a.id = p.artist_id
               WHERE l.user_id = ?1
               GROUP BY 1, 2"#,
            user,
            now.0,
            HEARD_PERIOD_MS
        )
        .fetch_all(self.reader())
        .await?;
        let count = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
        // What a client submitted is kept as it came: ids that aren't are no artist.
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let artist = Mbid::parse(r.mbid?.as_str()).ok()?;
                Some(ArtistHeard { artist, periods_ago: count(r.ago), listens: count(r.listens) })
            })
            .collect())
    }

    /// The user's marks on artists of the library that have any.
    pub async fn artist_marks(&self, user: UserId) -> Result<Vec<ArtistMarks>> {
        let (user, scope) = (user.raw(), ExclusionScope::Recommendations.as_str());
        sqlx::query!(
            r#"WITH loved AS MATERIALIZED (
                   SELECT p.artist_id AS artist, count(*) AS n FROM liked k JOIN recording c ON c.id = k.recording_id
                   JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
                   WHERE k.user_id = ?1 AND k.feeling = 'love' GROUP BY 1)
               SELECT a.mbid AS "mbid!: String", ifnull(l.n, 0) AS "loved!: i64",
                      (SELECT stars FROM rating r WHERE r.user_id = ?1 AND r.artist_id = a.id) AS "stars?: i64",
                      EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?1 AND s.artist_id = a.id) AS "starred!: bool",
                      EXISTS (SELECT 1 FROM exclusion x WHERE x.user_id = ?1 AND x.artist_id = a.id AND x.scope = ?2)
                        AS "excluded!: bool"
               FROM artist a LEFT JOIN loved l ON l.artist = a.id
               WHERE a.mbid IS NOT NULL AND (l.n IS NOT NULL
                  OR a.id IN (SELECT artist_id FROM rating WHERE user_id = ?1)
                  OR a.id IN (SELECT artist_id FROM star WHERE user_id = ?1)
                  OR a.id IN (SELECT artist_id FROM exclusion WHERE user_id = ?1))"#,
            user,
            scope
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| {
            Ok(ArtistMarks {
                artist: mbid("artist", &r.mbid)?,
                loved_songs: u32::try_from(r.loved).unwrap_or(u32::MAX),
                stars: r.stars.and_then(|s| u8::try_from(s).ok()),
                starred: r.starred,
                excluded: r.excluded,
            })
        })
        .collect()
    }

    /// The artists the user doesn't want suggested.
    pub async fn dismissed_artists(&self, user: UserId) -> Result<Vec<Mbid<Artist>>> {
        let user = user.raw();
        sqlx::query_scalar!("SELECT mbid FROM dismissed_artist WHERE user_id = ?", user)
            .fetch_all(self.reader())
            .await?
            .iter()
            .map(|m| mbid("dismissed_artist", m))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::device::DeviceKind;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    use chorus_domain::user::UserName;
    use chorus_metadata::lookup::RelatedRecord;
    use chorus_metadata::model::{Facts, RecordRef, Share};

    use super::*;
    use crate::testutil::{add_file, file, store};

    const BURIAL: &str = "11111111-1111-4111-8111-111111111111";
    const KODE9: &str = "22222222-2222-4222-8222-222222222222";
    const ACTRESS: &str = "33333333-3333-4333-8333-333333333333";

    fn id(s: &str) -> Mbid<Artist> {
        Mbid::parse(s).unwrap()
    }

    fn says(source: Source, near: &[(&str, u32)]) -> Record {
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

    #[tokio::test]
    async fn listens_count_for_the_linked_artist_or_the_one_they_name() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/a.opus", "Archangel", 1, Codec::Opus);
        for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
            a.mbid = Some(id(BURIAL));
        }
        let (recording, _) = add_file(&store, &f).await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let kind = DeviceKind::Scrobbler;
        let client = tx.create_device(user, "pano", kind, kind.default_scopes(), false).await.unwrap();
        let now = UnixMs(1_700_000_000_000);
        let mut listen = async |who: &str, title: &str, recording, named: Option<&str>, ago: i64| {
            let mut text = ListenText::new(who, title, None).unwrap();
            text.artist_mbids = named.map(id).into_iter().collect();
            let (at, origin) = (UnixMs(now.0 - ago), ListenOrigin::External { client });
            let l = NewListen { user, at, text, origin, recording };
            tx.insert_listen(&l, None, None).await.unwrap();
        };
        // The library's song, though the client named somebody else; then an artist it doesn't have,
        // twice long ago; then nobody known.
        listen("Burial", "Archangel", Some(recording), Some(ACTRESS), 1_000).await;
        listen("Kode9", "9 Samurai", None, Some(KODE9), HEARD_PERIOD_MS * 2 + 5).await;
        listen("Kode9", "Black Sun", None, Some(KODE9), HEARD_PERIOD_MS * 2 + 9).await;
        listen("Nobody", "Nothing", None, None, 5).await;
        tx.commit().await.unwrap();

        let mut heard = store.artists_heard(user, now).await.unwrap();
        heard.sort_by_key(|h| h.periods_ago);
        let heard: Vec<_> = heard.into_iter().map(|h| (h.artist, h.periods_ago, h.listens)).collect();
        assert_eq!(heard, [(id(BURIAL), 0, 1), (id(KODE9), 2, 2)]);
        assert_eq!(
            store.artists_to_relate(Source::ListenBrainz, now, 9).await.unwrap(),
            [id(BURIAL)],
            "two listens are not enough"
        );
        let mut tx = store.write().await.unwrap();
        // Ten minutes apart: closer ones are one listen.
        for n in 0..3 {
            let mut text = ListenText::new("Kode9", "Ghosts", None).unwrap();
            text.artist_mbids = vec![id(KODE9)];
            let (at, origin) = (UnixMs(now.0 - n * 600_000), ListenOrigin::External { client });
            let l = NewListen { user, at, text, origin, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();
        let mut both = [id(BURIAL), id(KODE9)];
        both.sort_by_key(ToString::to_string);
        let asked = store.artists_to_relate(Source::ListenBrainz, now, 9).await.unwrap();
        assert_eq!(asked, both, "an artist the library lacks, played often");
        let known = store.known_artists(&[id(BURIAL), id(KODE9)]).await.unwrap();
        assert_eq!((known.len(), known[&id(BURIAL)].name.as_str()), (1, "Burial"));

        let mut tx = store.write().await.unwrap();
        assert!(tx.dismiss_artist(user, id(KODE9), true).await.unwrap());
        assert!(!tx.dismiss_artist(user, id(KODE9), true).await.unwrap(), "already");
        tx.commit().await.unwrap();
        assert_eq!(store.dismissed_artists(user).await.unwrap(), [id(KODE9)]);
    }
}
