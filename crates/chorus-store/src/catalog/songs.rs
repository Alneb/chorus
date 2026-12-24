//! A recording with its appearances and roles.

use std::collections::HashMap;

use chorus_domain::catalog::{CreditRole, FactSource, HiddenRows};
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup, Track};
use chorus_domain::id::{Id, Uid};
use chorus_domain::key::NameKey;
use chorus_domain::title::RecordingVersion;

use super::{CreditPartRow, opt_wire, raw_ids, take_in_order, u64_of, wire};
use crate::browse::{id_list, u32_of, uid_of};
use crate::{RelatedHere, Result, Store, VersionHere};

/// A recording with where it appears and who did what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingDetail {
    pub id: Id<Recording>,
    pub uid: Uid<Recording>,
    pub title: String,
    pub credit: Vec<CreditPartRow>,
    pub duration_ms: Option<u64>,
    pub isrc: Option<String>,
    pub mbid: Option<String>,
    pub version: Option<RecordingVersion>,
    pub hidden: bool,
    /// A file of it is here.
    pub owned: bool,
    pub appearances: Vec<AppearanceRow>,
    pub roles: Vec<RoleRow>,
    /// The song it is a version of, and the other versions here.
    pub versions: Vec<VersionHere>,
    /// The songs here it was made from, or that were made from it.
    pub related: Vec<RelatedHere>,
    /// The songs it is a medley of, in their order.
    pub medley_songs: Vec<VersionHere>,
    /// The medleys here it is in.
    pub medleys: Vec<VersionHere>,
}

/// A recording on one edition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceRow {
    pub track_uid: Uid<Track>,
    pub release_uid: Uid<Release>,
    pub release_title: String,
    pub group_uid: Uid<ReleaseGroup>,
    pub disc: u32,
    pub position: Option<u32>,
    pub number: Option<String>,
    /// The title as this edition prints it.
    pub title: String,
}

/// "Who did what" on a recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRow {
    pub artist_uid: Uid<Artist>,
    pub name: String,
    pub role: CreditRole,
    pub credited_as: Option<String>,
    /// What more is known of it: instruments, "lead vocals", "additional".
    pub what: Vec<String>,
    pub source: FactSource,
}

/// A person is named once for what they did, by the first who says it (the files before MusicBrainz), with what another
/// source knows beside it.
fn add_role(known: &mut Vec<RoleRow>, role: RoleRow) {
    let name = NameKey::artist(&role.name);
    let same =
        |k: &&mut RoleRow| k.role == role.role && (k.artist_uid == role.artist_uid || NameKey::artist(&k.name) == name);
    match known.iter_mut().find(same) {
        Some(k) if k.what.is_empty() => k.what = role.what,
        Some(_) => {}
        None => known.push(role),
    }
}

impl Store {
    /// A recording with its appearances (editions the read shows) and roles.
    pub async fn recording_detail(&self, id: Id<Recording>, hidden: HiddenRows) -> Result<Option<RecordingDetail>> {
        Ok(self.recording_details(&[id], hidden).await?.into_iter().next())
    }

    /// [`Self::recording_detail`] for many recordings, in the order given and in a fixed number
    /// of queries; absent (or hidden, unless included) ones are skipped.
    pub async fn recording_details(&self, ids: &[Id<Recording>], hidden: HiddenRows) -> Result<Vec<RecordingDetail>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        let heads = sqlx::query!(
            r#"SELECT rec.id AS "id!: i64", rec.uuid AS "uid!: String", al.text AS "title!: String", rec.credit_id AS "credit!: i64",
                      rec.duration_ms, rec.isrc, rec.mbid, rec.version, rec.hidden AS "hidden!: bool", rec.owned AS "owned!: bool"
               FROM recording rec JOIN recording_alias al ON al.recording_id = rec.id AND al.is_primary = 1
               WHERE rec.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let heads: Vec<_> = heads.into_iter().filter(|r| hidden.shows(r.hidden)).collect();
        if heads.is_empty() {
            return Ok(Vec::new());
        }
        let shown = id_list(&heads.iter().map(|r| r.id).collect::<Vec<_>>())?;
        let mut appearances: HashMap<i64, Vec<AppearanceRow>> = HashMap::new();
        for a in sqlx::query!(
            r#"SELECT t.recording_id AS "rec!: i64", t.uuid AS "track!: String", rel.uuid AS "release!: String",
                      ra.text AS "release_title!: String", g.uuid AS "group_uid!: String", m.position AS "disc!: i64",
                      t.position, t.number, t.title AS "title!: String"
               FROM track t
               JOIN release rel ON rel.id = t.release_id
               JOIN release_group g ON g.id = rel.release_group_id
               JOIN release_alias ra ON ra.release_id = rel.id AND ra.is_primary = 1
               JOIN medium m ON m.id = t.medium_id
               WHERE t.recording_id IN (SELECT value FROM json_each(?1)) AND (?2 OR rel.hidden = 0)
               ORDER BY t.recording_id, lower(ra.text) = lower(t.title), rel.date_year IS NULL, rel.date_year, rel.id, t.id"#,
            shown,
            all
        )
        .fetch_all(self.reader())
        .await?
        {
            appearances.entry(a.rec).or_default().push(AppearanceRow {
                track_uid: uid_of("track", a.track)?,
                release_uid: uid_of("release", a.release)?,
                release_title: a.release_title,
                group_uid: uid_of("release_group", a.group_uid)?,
                disc: u32_of(a.disc),
                position: a.position.map(u32_of),
                number: a.number,
                title: a.title,
            });
        }
        let mut roles = self.roles_of(&shown, all).await?;
        let mut versions = self.versions_here(&shown, all).await?;
        let mut related = self.related_here(&shown, all).await?;
        let credits = self.credits(&heads.iter().map(|r| r.credit).collect::<Vec<_>>()).await?;
        let mut out = HashMap::with_capacity(heads.len());
        for r in heads {
            let kin = related.remove(&r.id).unwrap_or_default();
            let (versions, related) =
                crate::versions::said_once(versions.remove(&r.id).unwrap_or_default(), kin.related);
            let detail = RecordingDetail {
                id: Id::from_raw(r.id),
                uid: uid_of("recording", r.uid)?,
                title: r.title,
                credit: credits.get(&r.credit).cloned().unwrap_or_default(),
                duration_ms: r.duration_ms.map(u64_of),
                isrc: r.isrc,
                mbid: r.mbid,
                version: opt_wire("recording", "version", r.version, RecordingVersion::parse)?,
                hidden: r.hidden,
                owned: r.owned,
                appearances: appearances.remove(&r.id).unwrap_or_default(),
                roles: roles.remove(&r.id).unwrap_or_default(),
                versions,
                related,
                medley_songs: kin.medley_songs,
                medleys: kin.medleys,
            };
            out.insert(detail.id, detail);
        }
        Ok(take_in_order(ids, out))
    }

    /// Who did what on these recordings (a JSON list of row ids), by row id.
    async fn roles_of(&self, shown: &str, all: bool) -> Result<HashMap<i64, Vec<RoleRow>>> {
        let mut roles: HashMap<i64, Vec<RoleRow>> = HashMap::new();
        // Recording, artist, name, role, credited as, source, what more.
        type Row = (i64, String, String, String, Option<String>, String, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT cr.recording_id, a.uuid, al.text, cr.role, cr.credited_as, cr.source, cr.attributes ->> '$.what'
             FROM credit_role cr
             JOIN artist a ON a.id = cr.artist_id
             JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
             WHERE cr.recording_id IN (SELECT value FROM json_each(?1)) AND (?2 OR a.hidden = 0)
             ORDER BY cr.recording_id, cr.role, al.sort_key, cr.source = 'musicbrainz', cr.id",
        )
        .bind(shown)
        .bind(all)
        .fetch_all(self.reader())
        .await?;
        for (recording, uid, name, role, credited_as, source, what) in rows {
            let role = RoleRow {
                artist_uid: uid_of("artist", uid)?,
                name,
                role: wire("credit_role", "role", role, CreditRole::parse)?,
                credited_as,
                what: what.as_deref().and_then(|w| serde_json::from_str(w).ok()).unwrap_or_default(),
                source: wire("credit_role", "source", source, FactSource::parse)?,
            };
            add_role(roles.entry(recording).or_default(), role);
        }
        // Who made the music or the words needn't be named as a writer as well.
        for of_song in roles.values_mut() {
            let made = |r: &RoleRow| matches!(r.role, CreditRole::Composer | CreditRole::Lyricist);
            let makers: Vec<NameKey> = of_song.iter().filter(|r| made(r)).map(|r| NameKey::artist(&r.name)).collect();
            of_song.retain(|r| r.role != CreditRole::Writer || !makers.contains(&NameKey::artist(&r.name)));
        }
        Ok(roles)
    }

    /// The recordings among `ids` the read shows (hidden ones only with `Include`), with their
    /// public ids: the cheap existence check of a copy list.
    pub async fn recordings_shown(
        &self,
        ids: &[Id<Recording>],
        hidden: HiddenRows,
    ) -> Result<HashMap<Id<Recording>, Uid<Recording>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid AS "uid!: String" FROM recording
               WHERE id IN (SELECT value FROM json_each(?1)) AND (?2 OR hidden = 0)"#,
            list,
            all
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| Ok((Id::from_raw(r.id), uid_of("recording", r.uid)?)))
        .collect()
    }
}
