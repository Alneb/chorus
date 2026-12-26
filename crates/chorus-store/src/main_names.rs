//! An artist's main name in MusicBrainz's spelling: "KING GIZZARD AND THE LIZARD WIZARD" is what the first file said,
//! and stays only until its record is known (the owner's rule: MusicBrainz's name unless a person set one).
//!
//! Only the spelling: a name in another script or another name altogether ("米津玄師" for Kenshi Yonezu) isn't what the
//! person's files say, and doesn't take its place.

use chorus_domain::change::{Change, Op};
use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::id::Id;
use chorus_domain::same_artist::loose_name;

use crate::{Result, Store};

impl Store {
    /// Spell main names as MusicBrainz does; returns how many artists it was.
    pub async fn spell_main_names(&self) -> Result<u32> {
        // One linked to two records of different names is left alone.
        let other: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT al.artist_id, al.text, min(c.value) FROM artist_alias al
             JOIN claim c ON c.artist_id = al.artist_id AND c.field = 'name' AND c.source = 'musicbrainz'
                         AND c.superseded_at IS NULL
             WHERE al.is_primary = 1 AND al.source <> 'user'
             GROUP BY al.artist_id HAVING count(DISTINCT c.value) = 1 AND min(c.value) <> al.text",
        )
        .fetch_all(self.reader())
        .await?;
        let misspelt: Vec<_> = other.into_iter().filter(|(_, ours, theirs)| same_name(ours, theirs)).collect();
        if misspelt.is_empty() {
            return Ok(0);
        }
        let mut tx = self.write().await?;
        for (artist, _, theirs) in &misspelt {
            sqlx::query("UPDATE artist_alias SET is_primary = 0 WHERE artist_id = ? AND is_primary = 1")
                .bind(artist)
                .execute(tx.conn())
                .await?;
            tx.insert_artist_alias(*artist, theirs, AliasSource::MusicBrainz, false).await?;
            // It may have been known already, as a hint for searches.
            sqlx::query(
                "UPDATE artist_alias SET is_primary = 1, kind = ?, source = ? WHERE artist_id = ? AND text = ?",
            )
            .bind(AliasKind::Name.as_str())
            .bind(AliasSource::MusicBrainz.as_str())
            .bind(artist)
            .bind(theirs)
            .execute(tx.conn())
            .await?;
            tx.record(Change::Artist { id: Id::from_raw(*artist), op: Op::Upsert });
        }
        tx.commit().await?;
        Ok(u32::try_from(misspelt.len()).unwrap_or(u32::MAX))
    }
}

fn same_name(ours: &str, theirs: &str) -> bool {
    let key = loose_name(ours);
    !key.is_empty() && key == loose_name(theirs)
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_metadata::model::{ArtistField, FieldId, RecordKind, RecordRef, Share, Source};

    use super::*;
    use crate::claim::{NewClaim, Origin};
    use crate::testutil::{add_file, file, store};

    /// An artist our file names `ours`, whose record says `theirs`.
    async fn linked(store: &Store, ours: &str, theirs: &str) -> i64 {
        let mut song = file(&format!("{ours}/1.opus"), "One", 1, Codec::Opus);
        for artist in song.tags.artists.iter_mut().chain(&mut song.tags.album_artists) {
            artist.name = ours.into();
        }
        add_file(store, &song).await;
        let id: i64 = sqlx::query_scalar("SELECT artist_id FROM artist_alias WHERE text = ?")
            .bind(ours)
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        let record = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id.to_string()).unwrap();
        let row = tx.put_payload(&record, "{}").await.unwrap();
        let claim = NewClaim {
            field: FieldId::Artist(ArtistField::Name),
            entity: id,
            value: theirs.into(),
            source: Source::MusicBrainz,
            share: Share::FULL,
        };
        tx.put_claims(Origin::Record(row), &[claim]).await.unwrap();
        tx.commit().await.unwrap();
        id
    }

    #[tokio::test]
    async fn the_records_spelling_is_taken_and_no_other_name() {
        let (store, _dir) = store().await;
        linked(&store, "KING GIZZARD AND THE LIZARD WIZARD", "King Gizzard & the Lizard Wizard").await;
        linked(&store, "Heroes Del Silencio", "Héroes del Silencio").await;
        linked(&store, "Kenshi Yonezu", "米津玄師").await;
        linked(&store, "Rhapsody", "Rhapsody of Fire").await;
        let set = linked(&store, "OUTKAST", "OutKast").await;
        let mine = crate::Edit::RenameArtist(Id::from_raw(set), "Outkast".into());
        let mut tx = store.write().await.unwrap();
        tx.edit(&mine, &crate::Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();

        assert_eq!(store.spell_main_names().await.unwrap(), 2);
        let mut names: Vec<_> = store.artists().await.unwrap().into_iter().map(|a| a.name).collect();
        names.sort();
        let now = ["Héroes del Silencio", "Kenshi Yonezu", "King Gizzard & the Lizard Wizard", "Outkast", "Rhapsody"];
        assert_eq!(names, now);
        assert_eq!(store.spell_main_names().await.unwrap(), 0, "once");
    }
}
