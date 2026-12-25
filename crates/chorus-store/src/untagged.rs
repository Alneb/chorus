//! Files whose tags don't say whose song they are, or which, and what the sources say they hold [G-134]
//! (docs/design/TAGS-AND-RENAMER.md §Files without tags). One question (`identify_file`) per file: a yes writes
//! its tags, a no is remembered. What became of a search is kept in `lookup_cache` under [`Source::Auto`].

use std::collections::HashSet;

use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use chorus_domain::key::NameKey;
use chorus_domain::path::FileLoc;
use chorus_domain::source::Source;
use chorus_domain::tags::TagSet;
use chorus_domain::time::{DurationMs, UnixMs};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::library_dir::stored_at;
use crate::merge::{LinkCandidate, stored_candidate};
use crate::{Result, Store, StoreError, WriteTx};

/// A present file of the library that names no artist, or no title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntaggedFile {
    pub file: i64,
    pub recording: Id<Recording>,
    pub recording_uuid: String,
    pub at: FileLoc,
    pub mtime: UnixMs,
    /// Without it nothing can be told apart.
    pub duration: Option<DurationMs>,
}

/// What a yes writes, and into which file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagProposal {
    pub file: i64,
    pub tags: Vec<TagSet>,
}

impl TagProposal {
    /// From a review item's `features`.
    pub(crate) fn read(features: &str) -> Result<Self> {
        serde_json::from_str(features).map_err(|_| StoreError::Corrupt {
            table: "review_item",
            column: "features",
            value: features.to_owned(),
        })
    }
}

/// A row of [`Store::untagged_files`].
#[derive(sqlx::FromRow)]
struct UntaggedRow {
    file: i64,
    recording: i64,
    uuid: String,
    dir_path: String,
    path: String,
    mtime: i64,
    duration: Option<i64>,
}

impl Store {
    /// The present files, each of one whole song, that are credited to `unknown` (the name the scanner gives an
    /// artist no tag names) or have no title: the song is called as the file is and no tag says so, or "Track 03".
    pub async fn untagged_files(&self, unknown: &str) -> Result<Vec<UntaggedFile>> {
        let rows: Vec<UntaggedRow> = sqlx::query_as(
            "SELECT DISTINCT f.id AS file, rec.id AS recording, rec.uuid, d.path AS dir_path, f.path AS path,
                    f.mtime_ms AS mtime, c.duration_ms AS duration
             FROM artist_alias a JOIN artist_credit_part p ON p.artist_id = a.artist_id
             JOIN recording rec ON rec.credit_id = p.credit_id
             JOIN copy c ON c.recording_id = rec.id AND c.kind = 'local' AND c.segment_start_ms IS NULL
             JOIN file f ON f.id = c.file_id AND f.kind = 'audio' AND f.missing_since IS NULL
             JOIN library_dir d ON d.id = f.dir_id AND d.enabled = 1 AND d.role = 'library'
             WHERE a.key = ? AND rec.hidden = 0
             UNION
             SELECT f.id, rec.id, rec.uuid, d.path, f.path, f.mtime_ms, c.duration_ms
             FROM library_dir d JOIN file f ON f.dir_id = d.id AND f.kind = 'audio' AND f.missing_since IS NULL
             JOIN copy c ON c.file_id = f.id AND c.kind = 'local' AND c.segment_start_ms IS NULL
             JOIN recording rec ON rec.id = c.recording_id AND rec.hidden = 0
             JOIN recording_alias n ON n.recording_id = rec.id
             WHERE d.enabled = 1 AND d.role = 'library'
               AND (n.text GLOB '[Tt]rack [0-9]*'
                    OR instr('/' || f.path, '/' || n.text || '.') > 0
                       AND (SELECT NOT EXISTS (
                                SELECT 1 FROM json_each(t.tags, '$.tags') tag, json_each(tag.value, '$.items') item
                                WHERE lower(json_extract(item.value, '$.key'))
                                      IN ('tit2', 'tt2', 'title', char(169) || 'nam'))
                            FROM file_tags t WHERE t.file_id = f.id ORDER BY t.seen_at DESC LIMIT 1))
             ORDER BY dir_path, path",
        )
        .bind(NameKey::artist(unknown).as_str().to_owned())
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(UntaggedFile {
                    file: r.file,
                    recording: Id::from_raw(r.recording),
                    recording_uuid: r.uuid,
                    at: stored_at(&r.dir_path, &r.path)?,
                    mtime: UnixMs(r.mtime),
                    duration: r.duration.and_then(|d| u64::try_from(d).ok()).map(DurationMs),
                })
            })
            .collect()
    }

    /// The questions put to `source` that aren't to be asked again yet: answered, or nothing found lately.
    pub async fn lookups_kept(&self, source: Source) -> Result<HashSet<String>> {
        let keys: Vec<String> = sqlx::query_scalar(
            "SELECT query_key FROM lookup_cache WHERE source = ? AND (outcome <> 'not_found' OR check_again_at > ?)",
        )
        .bind(source.as_str())
        .bind(crate::now().0)
        .fetch_all(self.reader())
        .await?;
        Ok(keys.into_iter().collect())
    }
}

impl WriteTx {
    /// Ask the owner whether `file` is the song `candidates` say, with the tags a yes writes. False, and nothing
    /// asked, when this file was asked about before.
    pub async fn propose_tags(
        &mut self,
        file: &UntaggedFile,
        tags: &[TagSet],
        candidates: &[LinkCandidate],
        evidence: &[Evidence],
    ) -> Result<bool> {
        let text = |v: serde_json::Result<String>| v.map_err(|e| StoreError::Db(sqlx::Error::Encode(Box::new(e))));
        let (subjects, evidence) =
            (text(serde_json::to_string(&[&file.recording_uuid]))?, serde_json::to_string(evidence));
        let candidates_kept: Vec<_> = candidates.iter().map(stored_candidate).collect();
        let features = json!({"candidates": candidates_kept, "file": file.file, "tags": tags});
        let asked = sqlx::query(
            "INSERT INTO review_item (uuid, kind, subjects, evidence, features, scorer, confidence, created_at)
             SELECT ?1, 'identify_file', ?2, ?3, ?4, ?5, ?6, ?7
             WHERE NOT EXISTS (SELECT 1 FROM review_item r WHERE r.kind = 'identify_file' AND r.subjects = ?2
                               AND r.state <> 'expired' AND json_extract(r.features, '$.file') = ?8)",
        )
        .bind(crate::library::public_id())
        .bind(subjects)
        .bind(text(evidence)?)
        .bind(features.to_string())
        .bind(chorus_metadata::rules::RULE_SET)
        .bind(candidates.first().map(|c| c.confidence))
        .bind(self.now().0)
        .bind(file.file)
        .execute(self.conn())
        .await?;
        Ok(asked.rows_affected() > 0)
    }

    /// Drop the questions about files that aren't among `untagged` any more: tagged by hand, or gone.
    pub async fn expire_tag_proposals(&mut self, untagged: &[UntaggedFile]) -> Result<()> {
        let files = json!(untagged.iter().map(|f| f.file).collect::<Vec<_>>()).to_string();
        sqlx::query(
            "UPDATE review_item SET state = 'expired', decided_at = ?
             WHERE kind = 'identify_file' AND state = 'open'
               AND json_extract(features, '$.file') NOT IN (SELECT value FROM json_each(?))",
        )
        .bind(self.now().0)
        .bind(files)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::curation::ReviewState;
    use chorus_domain::entity::Review;
    use chorus_domain::tags::TagField;
    use chorus_metadata::model::{RecordKind, RecordRef};

    use super::*;
    use crate::merge::Actor;
    use crate::testutil::{add_file, artist, file, owner, store};
    use crate::{NewLocalFile, RawTagsJson, ReviewFilter, ReviewOutcome, ReviewRow, ReviewVerdict};

    const UNKNOWN: &str = "Unknown artist";

    fn nameless(path: &str, title: &str) -> NewLocalFile {
        let mut f = file(path, title, 1, Codec::Mp3);
        f.tags.artists = vec![artist(UNKNOWN)];
        f.tags.album_artists = vec![artist(UNKNOWN)];
        f
    }

    fn writes() -> Vec<TagSet> {
        vec![TagSet { field: TagField::Artist, values: vec!["Kate Bush".into()] }]
    }

    async fn propose(store: &Store, f: &UntaggedFile) -> bool {
        let candidate = LinkCandidate {
            record: RecordRef::new(Source::MusicBrainz, RecordKind::Recording, "mb").unwrap(),
            confidence: 0.9,
            shown: json!({"title": "Cloudbusting"}),
        };
        let mut tx = store.write().await.unwrap();
        let asked = tx
            .propose_tags(f, &writes(), &[candidate], &[Evidence::Text { core: "cloudbusting".into() }])
            .await
            .unwrap();
        tx.commit().await.unwrap();
        asked
    }

    async fn questions(store: &Store, state: ReviewState) -> Vec<ReviewRow> {
        let filter = ReviewFilter { state: Some(state), limit: 10, ..ReviewFilter::default() };
        store.reviews(filter).await.unwrap().0
    }

    #[tokio::test]
    async fn only_files_without_an_artist_are_untagged() {
        let (store, _dir) = store().await;
        add_file(&store, &file("Burial/Untrue/01.mp3", "Archangel", 1, Codec::Mp3)).await;
        let (recording, _) = add_file(&store, &nameless("Old/Cloudbusting.mp3", "Cloudbusting")).await;
        let found = store.untagged_files(UNKNOWN).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].recording, found[0].duration), (recording, Some(DurationMs(200_000))));
        assert_eq!(found[0].at.path().as_path(), std::path::Path::new("Old/Cloudbusting.mp3"));
    }

    #[tokio::test]
    async fn a_song_that_only_its_file_names_has_no_title() {
        let (store, _dir) = store().await;
        let tagged = |path: &str, title: &str, keys: &[&str]| {
            let items: Vec<_> = keys.iter().map(|k| json!({"key": k, "values": ["x"]})).collect();
            let raw = json!({"tags": [{"format": "x", "items": items}], "pictures": []}).to_string();
            let mut f = file(path, title, 1, Codec::Mp3);
            f.raw_tags = Some(RawTagsJson { hash: [0; 32], json: raw });
            f
        };
        for (path, title, keys) in [
            ("A/05 - Near Dark.mp3", "05 - Near Dark", &["TPE1"][..]),
            ("A/Archangel.mp3", "Archangel", &["TPE1", "TIT2"]),
            ("A/Raver.flac", "Raver", &["ARTIST", "title"]),
            ("A/Shell.m4a", "Shell", &["\u{a9}nam"]),
            ("A/07.mp3", "Track 07", &["TPE1", "TIT2"]),
        ] {
            add_file(&store, &tagged(path, title, keys)).await;
        }
        // Its tags weren't read: nothing is known of them.
        add_file(&store, &file("A/Etched.mp3", "Etched", 1, Codec::Mp3)).await;
        let found = store.untagged_files(UNKNOWN).await.unwrap();
        let names: Vec<_> = found.iter().map(|f| f.at.path().as_path().to_str().unwrap()).collect();
        assert_eq!(names, ["A/05 - Near Dark.mp3", "A/07.mp3"]);
    }

    #[tokio::test]
    async fn a_question_shows_what_it_writes_and_is_asked_once() {
        let (store, _dir) = store().await;
        add_file(&store, &nameless("Old/Cloudbusting.mp3", "Cloudbusting")).await;
        let f = store.untagged_files(UNKNOWN).await.unwrap().remove(0);
        assert!(propose(&store, &f).await);
        assert!(!propose(&store, &f).await, "it waits already");
        let open = questions(&store, ReviewState::Open).await;
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].writes, Some(TagProposal { file: f.file, tags: writes() }));
        assert_eq!((open[0].candidates.len(), open[0].confidence), (1, Some(0.9)));

        let mut tx = store.write().await.unwrap();
        tx.expire_tag_proposals(std::slice::from_ref(&f)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(questions(&store, ReviewState::Open).await.len(), 1, "it still has no tags");
        let mut tx = store.write().await.unwrap();
        tx.expire_tag_proposals(&[]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(questions(&store, ReviewState::Expired).await.len(), 1);
    }

    #[tokio::test]
    async fn a_no_is_remembered_until_it_is_undone() {
        let (store, _dir) = store().await;
        add_file(&store, &nameless("Old/Cloudbusting.mp3", "Cloudbusting")).await;
        let f = store.untagged_files(UNKNOWN).await.unwrap().remove(0);
        assert!(propose(&store, &f).await);
        let item: Id<Review> = questions(&store, ReviewState::Open).await[0].id;
        let user = owner(&store).await;
        let mut tx = store.write().await.unwrap();
        let done = tx.decide_review(item, ReviewVerdict::Reject, user).await.unwrap();
        tx.commit().await.unwrap();
        let ReviewOutcome::KeptApart { event } = done else { panic!("{done:?}") };
        assert!(!propose(&store, &f).await, "a no is a no");

        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::User(user)).await.unwrap();
        tx.commit().await.unwrap();
        let mut tx = store.write().await.unwrap();
        let done = tx.decide_review(item, ReviewVerdict::Accept, user).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(done, ReviewOutcome::Written);
        assert_eq!(questions(&store, ReviewState::Open).await.len(), 0);
    }
}
