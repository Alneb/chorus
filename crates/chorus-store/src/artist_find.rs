//! Artists no source knows yet, with what could tell them from their namesakes [G-102].

use chorus_domain::entity::Artist;
use chorus_domain::id::Id;
use chorus_metadata::model::{EntityKind, Source};

use crate::{Result, Store, WriteTx};

/// An artist to look for by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistToFind {
    pub artist: Id<Artist>,
    pub name: String,
    /// Titles of some of their albums here.
    pub albums: Vec<String>,
}

impl WriteTx {
    /// MusicBrainz names the artist's item: one found by name was a guess, and goes with what it said
    /// and showed. (`Store::wikidata_named` offers only an item that differs from the guess.)
    pub async fn drop_item_found_by_name(&mut self, artist: Id<Artist>) -> Result<()> {
        let (id, now) = (artist.raw(), self.now().0);
        let guesses = sqlx::query!(
            "DELETE FROM source_link WHERE artist_id = ? AND source = 'wikidata' AND method = 'text' AND state = 'linked'",
            id
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if guesses == 0 {
            return Ok(());
        }
        sqlx::query!(
            "UPDATE claim SET superseded_at = ? WHERE artist_id = ? AND source = 'wikidata' AND record_id IS NOT NULL
               AND superseded_at IS NULL",
            now,
            id
        )
        .execute(self.conn())
        .await?;
        self.drop_derived(EntityKind::Artist, id, Source::Wikidata).await?;
        self.touch_claimed(EntityKind::Artist, id).await
    }
}

impl Store {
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
