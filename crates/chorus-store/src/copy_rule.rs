//! A user's copy rules (`copy_rule`, design/COPY-RULES.md): which copy plays, by format, source
//! or stream, at an edition, an album, an artist or everything, per network. Read here and set
//! by the user; applied by `browse::served_copy` through `chorus_domain::copy_rule::resolve`.

use chorus_domain::asset::Provenance;
use chorus_domain::audio::Codec;
use chorus_domain::change::Change;
use chorus_domain::copy_rule::{Network, Prefer, RuleTarget};
use chorus_domain::entity::CopyRule;
use chorus_domain::id::{Id, Uid, UserId};

use crate::{Result, Store, StoreError, WriteTx};

/// One stored rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRuleRow {
    pub id: Id<CopyRule>,
    pub uid: Uid<CopyRule>,
    pub target: RuleTarget,
    pub network: Network,
    pub prefer: Prefer,
}

fn corrupt(column: &'static str, value: &str) -> StoreError {
    StoreError::Corrupt { table: "copy_rule", column, value: value.to_owned() }
}

impl Store {
    /// Every rule of `user`, oldest first.
    pub async fn copy_rules(&self, user: UserId) -> Result<Vec<CopyRuleRow>> {
        let u = user.raw();
        let rows = sqlx::query!(
            r#"SELECT q.id AS "id!: i64", q.uuid AS "uuid!: String", q.level AS "level!: String",
                      q.release_id, q.release_group_id, q.artist_id, q.network AS "network!: String",
                      q.prefer AS "prefer!: String", q.codec, q.provenance
               FROM copy_rule q
               WHERE q.user_id = ? ORDER BY q.id"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let target = match (r.level.as_str(), r.release_id, r.release_group_id, r.artist_id) {
                    ("edition", Some(e), None, None) => RuleTarget::Edition(Id::from_raw(e)),
                    ("album", None, Some(g), None) => RuleTarget::Album(Id::from_raw(g)),
                    ("artist", None, None, Some(a)) => RuleTarget::Artist(Id::from_raw(a)),
                    ("all", None, None, None) => RuleTarget::All,
                    _ => return Err(corrupt("level", &r.level)),
                };
                let prefer = match r.prefer.as_str() {
                    "codec" => {
                        Prefer::Codec(r.codec.as_deref().and_then(Codec::parse).ok_or_else(|| corrupt("codec", "?"))?)
                    }
                    "lossless" => Prefer::Lossless,
                    "smallest" => Prefer::Smallest,
                    "provenance" => Prefer::Provenance(
                        r.provenance
                            .as_deref()
                            .and_then(Provenance::parse)
                            .ok_or_else(|| corrupt("provenance", "?"))?,
                    ),
                    "stream" => Prefer::Stream,
                    other => return Err(corrupt("prefer", other)),
                };
                Ok(CopyRuleRow {
                    id: Id::from_raw(r.id),
                    uid: Uid::parse(&r.uuid).map_err(|_| corrupt("uuid", &r.uuid))?,
                    target,
                    network: Network::parse(&r.network).ok_or_else(|| corrupt("network", &r.network))?,
                    prefer,
                })
            })
            .collect()
    }
}

impl WriteTx {
    /// Set `user`'s rule for `target` on `network`, replacing the one there (its id changes).
    /// Returns the new rule's id.
    pub async fn set_copy_rule(
        &mut self,
        user: UserId,
        target: RuleTarget,
        network: Network,
        prefer: &Prefer,
    ) -> Result<Id<CopyRule>> {
        let u = user.raw();
        let (edition, album, artist) = match target {
            RuleTarget::Edition(e) => (Some(e.raw()), None, None),
            RuleTarget::Album(g) => (None, Some(g.raw()), None),
            RuleTarget::Artist(a) => (None, None, Some(a.raw())),
            RuleTarget::All => (None, None, None),
        };
        let (kind, codec, provenance) = match prefer {
            Prefer::Codec(c) => ("codec", Some(c.as_str()), None),
            Prefer::Lossless => ("lossless", None, None),
            Prefer::Smallest => ("smallest", None, None),
            Prefer::Provenance(p) => ("provenance", None, Some(p.as_str())),
            Prefer::Stream => ("stream", None, None),
        };
        let (level, net, now) = (target.level().as_str(), network.as_str(), self.now().0);
        sqlx::query!(
            "DELETE FROM copy_rule WHERE user_id = ? AND level = ? AND release_id IS ? AND release_group_id IS ?
               AND artist_id IS ? AND network = ?",
            u,
            level,
            edition,
            album,
            artist,
            net
        )
        .execute(self.conn())
        .await?;
        let uuid = crate::library::public_id();
        let id = sqlx::query_scalar!(
            r#"INSERT INTO copy_rule (uuid, user_id, level, release_id, release_group_id, artist_id, network, prefer,
                                      codec, provenance, created_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            u,
            level,
            edition,
            album,
            artist,
            net,
            kind,
            codec,
            provenance,
            now
        )
        .fetch_one(self.conn())
        .await?;
        self.record(Change::CopyRules { user });
        Ok(Id::from_raw(id))
    }

    /// Delete one of `user`'s rules. Returns whether it was theirs and existed.
    pub async fn delete_copy_rule(&mut self, user: UserId, rule: Id<CopyRule>) -> Result<bool> {
        let (u, r) = (user.raw(), rule.raw());
        let gone =
            sqlx::query!("DELETE FROM copy_rule WHERE id = ? AND user_id = ?", r, u).execute(self.conn()).await?;
        let gone = gone.rows_affected() > 0;
        if gone {
            self.record(Change::CopyRules { user });
        }
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{add_file, artist, file, store};

    /// A rule was lost with its artist when their only file was retagged, and stayed lost when the tag
    /// was put right again.
    #[tokio::test]
    async fn a_rule_for_an_artist_outlives_a_retag() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/1.flac", "Archangel", 1, Codec::Flac);
        add_file(&store, &f).await;
        let burial = store.artists().await.unwrap()[0].id;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        tx.set_copy_rule(user, RuleTarget::Artist(burial), Network::Mobile, &Prefer::Smallest).await.unwrap();
        tx.commit().await.unwrap();

        for name in ["Buriall", "Burial"] {
            f.tags.artists = vec![artist(name)];
            f.tags.album_artists = vec![artist(name)];
            add_file(&store, &f).await;
            let mut tx = store.write().await.unwrap();
            tx.settle_library().await.unwrap();
            tx.commit().await.unwrap();
        }
        let rules = store.copy_rules(user).await.unwrap();
        assert_eq!(rules.iter().map(|r| r.target).collect::<Vec<_>>(), [RuleTarget::Artist(burial)]);
        assert_eq!(store.artists().await.unwrap()[0].id, burial, "the same artist again");
    }
}
