//! Who else is called as our artist is [G-235]. A source's search knows albums and songs only by the name the source
//! writes their artist in: "Hana Kato" finds nothing by 加藤花. The search of artists knows all their names.

use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::Query;
use chorus_metadata::model::{Facts, RecordKind};
use chorus_metadata::normal::NameKey;
use chorus_store::LookupAnswer;

use super::{AnySource, Metadata, MetadataError, names};

/// Hits read of the search (one request), and the artists among them whose work is then looked for.
const MAX_HITS: usize = 15;
const MAX_CALLED: usize = 3;

impl Metadata {
    /// The ids of the artists of other names who are called as the first of `ours` is too, and `book` with their
    /// names. `None`: nobody, or `ours` has its artists' ids, which were asked by already. A name that nobody else has
    /// is asked about again as late as any question without an answer.
    pub(super) async fn called_so(
        &self,
        source: &dyn AnySource,
        ours: &Facts,
        book: &AliasBook,
    ) -> Result<Option<(Vec<String>, AliasBook)>, MetadataError> {
        let Some(name) = ours.artists.first().filter(|_| ours.artist_mbids.is_empty() && ours.title.is_some()) else {
            return Ok(None);
        };
        if !source.can().kinds.contains(&RecordKind::Artist) {
            return Ok(None);
        }
        let key = format!("called:{}", NameKey::artist(name).as_str());
        if self.store.lookup_is_kept(source.name(), &key).await? {
            return Ok(None);
        }
        let facts = Facts { title: Some(name.clone()), ..Facts::default() };
        let asked = Query { kind: RecordKind::Artist, facts, tracks: Vec::new(), partial: false };
        let (mut known, mut ids) = (book.clone(), Vec::new());
        for artist in source.find(&asked, MAX_HITS).await? {
            let Some(theirs) = artist.facts.title.clone() else { continue };
            // By that very name they were looked for already.
            if ids.len() == MAX_CALLED || AliasBook::default().same(name, &theirs) {
                continue;
            }
            let mut with = known.clone();
            names(&artist, &mut with);
            if with.same(name, &theirs) {
                known = with;
                ids.push(artist.reference.external_id().to_owned());
            }
        }
        if ids.is_empty() {
            let mut tx = self.store.write().await?;
            tx.put_lookup(source.name(), &key, LookupAnswer::NotFound).await?;
            tx.commit().await?;
            return Ok(None);
        }
        Ok(Some((ids, known)))
    }
}
