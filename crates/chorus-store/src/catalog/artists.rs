//! An artist's profile: names, relations and albums.

use std::collections::HashMap;

use chorus_domain::catalog::{ArtistKind, ArtistRelationKind, FactSource, HiddenRows};
use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, Uid};

use super::{GroupRow, opt_wire, raw_ids, take_in_order, wire};
use crate::browse::{id_list, uid_of};
use crate::{Result, Store};

/// One spelling of an artist's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasRow {
    pub text: String,
    pub kind: AliasKind,
    pub source: AliasSource,
    pub primary: bool,
}

/// A relation, seen from the artist asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationRow {
    pub kind: ArtistRelationKind,
    /// `true`: "this artist `kind` other" (from → to); `false`: "other `kind` this artist".
    pub outgoing: bool,
    pub other_uid: Uid<Artist>,
    pub other_name: String,
    pub begin: Option<String>,
    pub end: Option<String>,
    pub source: FactSource,
}

/// An artist's profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistProfileRow {
    pub id: Id<Artist>,
    pub uid: Uid<Artist>,
    pub name: String,
    pub sort_name: Option<String>,
    pub kind: Option<ArtistKind>,
    pub disambiguation: Option<String>,
    pub mbid: Option<String>,
    pub hidden: bool,
    /// An owned release credits them: they are in the library's artist list.
    pub owned: bool,
    /// What they play, the strongest first.
    pub genres: Vec<String>,
    pub aliases: Vec<AliasRow>,
    pub relations: Vec<RelationRow>,
    /// The albums whose editions credit the artist, oldest first.
    pub groups: Vec<GroupRow>,
}

impl Store {
    /// An artist's profile: names, relations (to artists the read shows), and albums.
    pub async fn artist_profile(&self, id: Id<Artist>, hidden: HiddenRows) -> Result<Option<ArtistProfileRow>> {
        Ok(self.artist_profiles(&[id], hidden).await?.into_iter().next())
    }

    /// [`Self::artist_profile`] for many artists, in the order given and in a fixed number of
    /// queries; absent (or hidden, unless included) ones are skipped.
    pub async fn artist_profiles(&self, ids: &[Id<Artist>], hidden: HiddenRows) -> Result<Vec<ArtistProfileRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        let heads = sqlx::query!(
            r#"SELECT a.id AS "id!: i64", a.uuid AS "uid!: String", al.text AS "name!: String", a.sort_name, a.kind,
                      a.disambiguation, a.mbid, a.hidden AS "hidden!: bool", a.owned AS "owned!: bool"
               FROM artist a JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE a.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let heads: Vec<_> = heads.into_iter().filter(|a| hidden.shows(a.hidden)).collect();
        if heads.is_empty() {
            return Ok(Vec::new());
        }
        let shown = id_list(&heads.iter().map(|a| a.id).collect::<Vec<_>>())?;
        let mut aliases = self.aliases_of(&shown).await?;
        let mut relations = self.relations_of(&shown, all).await?;
        let mut albums = self.albums_of(&shown, hidden).await?;
        let mut genres = self.genres_shown(&heads.iter().map(|a| Id::from_raw(a.id)).collect::<Vec<_>>()).await?;
        let mut out = HashMap::with_capacity(heads.len());
        for a in heads {
            let row = ArtistProfileRow {
                id: Id::from_raw(a.id),
                uid: uid_of("artist", a.uid)?,
                name: a.name,
                sort_name: a.sort_name,
                kind: opt_wire("artist", "kind", a.kind, ArtistKind::parse)?,
                disambiguation: a.disambiguation,
                mbid: a.mbid,
                hidden: a.hidden,
                owned: a.owned,
                genres: genres.remove(&Id::from_raw(a.id)).unwrap_or_default(),
                aliases: aliases.remove(&a.id).unwrap_or_default(),
                relations: relations.remove(&a.id).unwrap_or_default(),
                groups: albums.remove(&a.id).unwrap_or_default(),
            };
            out.insert(row.id, row);
        }
        Ok(take_in_order(ids, out))
    }

    /// The aliases of the artists in `list` (a JSON id list), primary first, by artist id.
    async fn aliases_of(&self, list: &str) -> Result<HashMap<i64, Vec<AliasRow>>> {
        let mut aliases: HashMap<i64, Vec<AliasRow>> = HashMap::new();
        for x in sqlx::query!(
            r#"SELECT artist_id AS "artist!: i64", text AS "text!: String", kind AS "kind!: String",
                      source AS "source!: String", is_primary AS "primary!: bool"
               FROM artist_alias WHERE artist_id IN (SELECT value FROM json_each(?1))
               ORDER BY artist_id, is_primary DESC, sort_key, text"#,
            list
        )
        .fetch_all(self.reader())
        .await?
        {
            aliases.entry(x.artist).or_default().push(AliasRow {
                text: x.text,
                kind: wire("artist_alias", "kind", x.kind, AliasKind::parse)?,
                source: wire("artist_alias", "source", x.source, AliasSource::parse)?,
                primary: x.primary,
            });
        }
        Ok(aliases)
    }

    /// The relations of the artists in `shown` (a JSON id list), by artist id. One between two artists of the list
    /// stands under each, as each one reads it.
    async fn relations_of(&self, shown: &str, all: bool) -> Result<HashMap<i64, Vec<RelationRow>>> {
        let mut relations: HashMap<i64, Vec<RelationRow>> = HashMap::new();
        for x in sqlx::query!(
            r#"SELECT me.id AS "me!: i64", r.kind AS "kind!: String", (r.from_artist = me.id) AS "outgoing!: bool",
                      o.uuid AS "uid!: String", oal.text AS "name!: String", r.begin_date, r.end_date, r.source AS "source!: String"
               FROM artist me
               JOIN artist_relation r ON r.from_artist = me.id OR r.to_artist = me.id
               JOIN artist o ON o.id = CASE WHEN r.from_artist = me.id THEN r.to_artist ELSE r.from_artist END
               JOIN artist_alias oal ON oal.artist_id = o.id AND oal.is_primary = 1
               WHERE me.id IN (SELECT value FROM json_each(?1)) AND (?2 OR o.hidden = 0)
               ORDER BY me.id, r.kind, oal.sort_key, r.id"#,
            shown,
            all
        )
        .fetch_all(self.reader())
        .await?
        {
            relations.entry(x.me).or_default().push(RelationRow {
                kind: wire("artist_relation", "kind", x.kind, ArtistRelationKind::parse)?,
                outgoing: x.outgoing,
                other_uid: uid_of("artist", x.uid)?,
                other_name: x.name,
                begin: x.begin_date,
                end: x.end_date,
                source: wire("artist_relation", "source", x.source, FactSource::parse)?,
            });
        }
        Ok(relations)
    }

    /// The albums of the artists in `shown` (a JSON id list), oldest first, by artist id. The group rows are built
    /// once for all of them.
    async fn albums_of(&self, shown: &str, hidden: HiddenRows) -> Result<HashMap<i64, Vec<GroupRow>>> {
        let credited = sqlx::query!(
            r#"SELECT p.artist_id AS "artist!: i64", r.release_group_id AS "group!: i64"
               FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
               WHERE p.artist_id IN (SELECT value FROM json_each(?1))
               GROUP BY p.artist_id, r.release_group_id
               ORDER BY p.artist_id, MIN(r.date_year) IS NULL, MIN(r.date_year), r.release_group_id"#,
            shown
        )
        .fetch_all(self.reader())
        .await?;
        let mut group_ids: Vec<i64> = credited.iter().map(|c| c.group).collect();
        group_ids.sort_unstable();
        group_ids.dedup();
        let groups: HashMap<i64, GroupRow> =
            self.group_rows(&group_ids, hidden).await?.into_iter().map(|g| (g.id.raw(), g)).collect();
        let mut albums: HashMap<i64, Vec<GroupRow>> = HashMap::new();
        for c in credited {
            if let Some(g) = groups.get(&c.group) {
                albums.entry(c.artist).or_default().push(g.clone());
            }
        }
        Ok(albums)
    }
}
