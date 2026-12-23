//! An edition that is only a piece of another one of its album goes into it (owner, 2026-12-22: one
//! concert had come three ways, as CDs, as downloads and as streams, and stood there as two albums).
//!
//! * A **piece** says so by what it lacks: songs without a number, numbers it doesn't reach (3, 24, 25
//!   of three files, also when they run on across the discs), or half the songs or fewer.
//! * It goes in when each of its songs is on the other one, whatever its ending, year and numbers
//!   say: its files become further copies there. An edition that has all it should, and says it is
//!   another ("Deluxe"), stays; so does a song only the other one has.
//! * Two pieces of one album, neither known to anybody, are one album with holes, unless they have
//!   different songs at one place.
//! * A stream that is several songs of the album in a row is no song of its own: it points at each
//!   (`medley_of`), and the edition's list leaves it out.
//!
//! An original that has all its songs stays beside a deluxe edition that has them too: both are whole.
//!
//! Every one is a merge in the journal, so it can be taken back, and is then never made again.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::matching::fold;
use chorus_domain::title::{Title, mentions_remaster};
use chorus_metadata::rules::Evidence;
use serde_json::{Map, Value, json};

use crate::identify::{IdentifyReport, subjects};
use crate::merge::{Decision, MergeKind, Step};
use crate::{Result, WriteTx};

/// How sure it is that an edition whose every song is on another one is that one.
const PIECE: f64 = 0.9;
/// Two pieces of one album, by its name alone.
const TWO_PIECES: f64 = 0.8;

/// How far the length of a track may be from that of the songs it holds.
const MEDLEY_MS: u64 = 4_000;

#[derive(Debug, Clone)]
struct OnIt {
    recording: i64,
    disc: i64,
    number: Option<i64>,
    ms: Option<u64>,
    /// Lower case without marks; its core.
    title: String,
    streamed: bool,
}

#[derive(Debug, Clone)]
struct Edition {
    id: i64,
    uuid: String,
    group: i64,
    title: String,
    known: bool,
    /// It may go into another one: nobody said what it is.
    loose: bool,
    owned: bool,
    barcode: Option<String>,
    songs: Vec<OnIt>,
}

impl Edition {
    fn has(&self, recording: i64) -> bool {
        self.songs.iter().any(|s| s.recording == recording)
    }

    /// It names itself another edition of the album.
    fn says_more(&self) -> bool {
        Title::parse(&self.title).has_edition_word() || mentions_remaster(&self.title)
    }

    /// One song it is named after, in a version it names: that song by itself, not what is left of an album.
    fn is_single(&self) -> bool {
        matches!(self.songs.as_slice(), [one] if one.title == fold(Title::parse(&self.title).core()))
            && self.says_more()
    }

    /// Songs without a number, or with numbers it doesn't reach: some are missing.
    fn has_holes(&self) -> bool {
        let mut discs: HashMap<i64, (i64, i64)> = HashMap::new();
        for s in &self.songs {
            let Some(n) = s.number else { return true };
            let (count, top) = discs.entry(s.disc).or_default();
            *count += 1;
            *top = (*top).max(n);
        }
        discs.values().any(|(count, top)| top > count)
            || discs.keys().max().is_some_and(|d| usize::try_from(*d).is_ok_and(|d| d > discs.len()))
    }

    /// Nothing it says of itself is against its going into `whole`.
    fn may_go_into(&self, whole: &Self) -> bool {
        let one_album = self.loose && self.id != whole.id && self.group == whole.group;
        let sold_alike = self.barcode.is_none() || self.barcode == whole.barcode;
        one_album && sold_alike && (whole.owned || !self.owned) && !self.songs.is_empty()
    }

    fn is_piece_of(&self, whole: &Self) -> bool {
        self.has_holes() || self.songs.len() * 2 <= whole.songs.len()
    }

    /// The songs of this edition, one after another on one disc, that `one` is: as long as they are
    /// together, and named after the first or all of them.
    fn in_a_row(&self, one: &OnIt) -> Option<Vec<i64>> {
        let ms = one.ms?;
        let mut songs: Vec<&OnIt> =
            self.songs.iter().filter(|s| s.number.is_some() && s.recording != one.recording).collect();
        songs.sort_by_key(|s| (s.disc, s.number));
        (0..songs.len()).find_map(|from| {
            let first = songs[from];
            if first.title.is_empty() || !one.title.contains(&first.title) {
                return None;
            }
            let mut long = 0;
            for (n, s) in songs[from..].iter().enumerate() {
                let place = i64::try_from(n).ok().and_then(|n| Some(first.number? + n));
                if s.disc != first.disc || s.number != place {
                    return None;
                }
                long += s.ms?;
                if n > 0 && long.abs_diff(ms) <= MEDLEY_MS {
                    return Some(songs[from..=from + n].iter().map(|s| s.recording).collect());
                }
                if long > ms + MEDLEY_MS {
                    return None;
                }
            }
            None
        })
    }
}

/// Different songs at one place: two editions, however many holes they have.
fn clash(a: &Edition, b: &Edition) -> bool {
    let at = |s: &OnIt| s.number.map(|n| (s.disc, n));
    a.songs.iter().any(|x| b.songs.iter().any(|y| x.recording != y.recording && at(x).is_some() && at(x) == at(y)))
}

/// What becomes of one edition beside another.
#[derive(Debug, Clone, PartialEq)]
enum Fate {
    Stays,
    /// It goes in; these of its streams are several songs in a row.
    Goes {
        confidence: f64,
        medleys: Vec<(i64, Vec<i64>)>,
    },
}

fn fate(p: &Edition, whole: &Edition) -> Fate {
    if !p.may_go_into(whole) {
        return Fate::Stays;
    }
    let mut medleys = Vec::new();
    for s in p.songs.iter().filter(|s| !whole.has(s.recording)) {
        match whole.in_a_row(s).filter(|_| s.streamed) {
            Some(songs) => medleys.push((s.recording, songs)),
            None => return two_pieces(p, whole),
        }
    }
    if p.songs.len() == whole.songs.len() && medleys.is_empty() {
        return two_pieces(p, whole);
    }
    if p.songs.len() > whole.songs.len() || ((p.says_more() || whole.says_more()) && !p.is_piece_of(whole)) {
        return Fate::Stays;
    }
    Fate::Goes { confidence: PIECE, medleys }
}

/// Two editions with holes that nobody knows: the one that says more of itself goes into the plainer.
fn two_pieces(p: &Edition, other: &Edition) -> Fate {
    let into_it = (p.says_more(), other.songs.len(), other.id) > (other.says_more(), p.songs.len(), p.id);
    if p.is_single() || other.known || !p.has_holes() || !other.has_holes() || clash(p, other) || !into_it {
        return Fate::Stays;
    }
    Fate::Goes { confidence: TWO_PIECES, medleys: Vec::new() }
}

impl WriteTx {
    /// Put every piece into its edition.
    pub(crate) async fn join_fragments(&mut self, report: &mut IdentifyReport) -> Result<()> {
        let albums = self.albums_of_several().await?;
        let refused = self.refused_pairs().await?;
        for mut editions in albums {
            // Fullest first, one MusicBrainz knows before others.
            editions.sort_by_key(|e| (!e.known, std::cmp::Reverse(e.songs.len()), e.id));
            while let Some((p, whole, confidence, medleys)) = pair(&editions, &refused) {
                let (from, into) = (editions[p].clone(), editions[whole].clone());
                let mut steps = Vec::new();
                for (medley, songs) in medleys {
                    self.relate_medley(Id::from_raw(medley), &songs, &mut steps).await?;
                }
                let shared = from.songs.iter().filter(|s| into.has(s.recording)).count();
                let evidence = vec![
                    Evidence::Text { core: Title::parse(&into.title).core_key().into_string() },
                    Evidence::SharedRecordings { count: shared },
                ];
                let why = Decision::by_rule(evidence, confidence);
                self.merge_after(MergeKind::Release, from.id, into.id, &why, steps).await?;
                report.releases_merged += 1;
                let more: Vec<OnIt> = from.songs.into_iter().filter(|s| !into.has(s.recording)).collect();
                editions[whole].songs.extend(more);
                editions.remove(p);
            }
        }
        Ok(())
    }

    /// The albums with more than one visible edition, and what is on each.
    async fn albums_of_several(&mut self) -> Result<Vec<Vec<Edition>>> {
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", r.uuid AS "uuid!: String", r.release_group_id AS "group!: i64", a.text AS "title!: String",
                      r.mbid IS NOT NULL AS "known!: bool", r.owned AS "owned!: bool", r.barcode,
                      (r.mbid IS NULL AND r.disambiguation IS NULL AND NOT (g.default_pinned = 1 AND g.default_release_id = r.id)) AS "loose!: bool"
               FROM release r JOIN release_group g ON g.id = r.release_group_id
               JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
               WHERE r.hidden = 0 AND EXISTS (SELECT 1 FROM release o WHERE o.release_group_id = g.id AND o.id <> r.id AND o.hidden = 0)
               ORDER BY g.id, r.id"#
        )
        .fetch_all(self.conn())
        .await?;
        let list = crate::browse::id_list(&rows.iter().map(|r| r.id).collect::<Vec<_>>())?;
        let songs = sqlx::query!(
            r#"SELECT t.release_id AS "release!: i64", t.recording_id AS "recording!: i64", m.position AS "disc!: i64",
                      t.position AS number, coalesce(t.duration_ms, r.duration_ms) AS "ms?: i64", t.title AS "title!: String",
                      NOT EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.kind <> 'remote') AS "streamed!: bool"
               FROM track t JOIN medium m ON m.id = t.medium_id JOIN recording r ON r.id = t.recording_id
               WHERE t.release_id IN (SELECT value FROM json_each(?)) ORDER BY t.id"#,
            list
        )
        .fetch_all(self.conn())
        .await?;
        let mut on: HashMap<i64, Vec<OnIt>> = HashMap::new();
        for s in songs {
            on.entry(s.release).or_default().push(OnIt {
                recording: s.recording,
                disc: s.disc,
                number: s.number,
                ms: s.ms.and_then(|ms| u64::try_from(ms).ok()),
                title: fold(Title::parse(&s.title).core()),
                streamed: s.streamed,
            });
        }
        let mut albums: Vec<Vec<Edition>> = Vec::new();
        for r in rows {
            let e = Edition {
                songs: on.remove(&r.id).unwrap_or_default(),
                id: r.id,
                uuid: r.uuid,
                group: r.group,
                title: r.title,
                known: r.known,
                loose: r.loose,
                owned: r.owned,
                barcode: r.barcode,
            };
            match albums.last_mut() {
                Some(a) if a[0].group == e.group => a.push(e),
                _ => albums.push(vec![e]),
            }
        }
        Ok(albums)
    }

    /// `medley` is these songs in a row.
    async fn relate_medley(&mut self, medley: Id<Recording>, songs: &[i64], steps: &mut Vec<Step>) -> Result<()> {
        let from = medley.raw();
        let one = |key: &str, value: Value| [(key.to_owned(), value)].into_iter().collect::<Map<String, Value>>();
        let numbered: Vec<(i64, Option<i64>, Option<String>)> = sqlx::query_as(
            "SELECT id, position, number FROM track WHERE recording_id = ? AND (position IS NOT NULL OR number IS NOT NULL)",
        )
        .bind(from)
        .fetch_all(self.conn())
        .await?;
        for (id, position, number) in numbered {
            let mut before = one("position", json!(position));
            before.insert("number".into(), json!(number));
            steps.push(Step::Updated { table: "track".into(), key: one("id", json!(id)), before });
        }
        // Its number was a place in some other list.
        sqlx::query!("UPDATE track SET position = NULL, number = NULL WHERE recording_id = ?", from)
            .execute(self.conn())
            .await?;
        for to in songs {
            let done = sqlx::query!(
                "INSERT OR IGNORE INTO recording_relation (from_recording, to_recording, kind, source, confidence)
                 VALUES (?, ?, 'medley_of', 'auto', ?)",
                from,
                to,
                PIECE
            )
            .execute(self.conn())
            .await?;
            if done.rows_affected() > 0 {
                let mut key = one("from_recording", json!(from));
                key.insert("to_recording".into(), json!(to));
                key.insert("kind".into(), json!("medley_of"));
                steps.push(Step::Inserted { table: "recording_relation".into(), keys: vec![key] });
            }
        }
        Ok(())
    }
}

type Pair = (usize, usize, f64, Vec<(i64, Vec<i64>)>);

/// The next piece of an album and the edition it goes into, smallest piece first.
fn pair(editions: &[Edition], refused: &HashSet<String>) -> Option<Pair> {
    (0..editions.len()).rev().find_map(|p| {
        editions.iter().enumerate().find_map(|(w, whole)| {
            let Fate::Goes { confidence, medleys } = fate(&editions[p], whole) else { return None };
            (!refused.contains(&subjects(&editions[p].uuid, &whole.uuid))).then_some((p, w, confidence, medleys))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identify::tests::{count, identify, kate};
    use crate::testutil::{add_file, store};

    /// Songs by recording, disc and number, a minute each.
    fn edition(id: i64, title: &str, songs: &[(i64, i64, i64)]) -> Edition {
        Edition {
            id,
            uuid: id.to_string(),
            group: 1,
            title: title.into(),
            known: false,
            loose: true,
            owned: true,
            barcode: None,
            songs: songs
                .iter()
                .map(|&(recording, disc, number)| OnIt {
                    recording,
                    disc,
                    number: Some(number),
                    ms: Some(60_000 + recording.unsigned_abs() * 1000),
                    title: format!("song {recording} end"),
                    streamed: false,
                })
                .collect(),
        }
    }

    fn row(from: i64, to: i64) -> Vec<(i64, i64, i64)> {
        (from..=to).map(|n| (n, 1, n)).collect()
    }

    fn goes(p: &Edition, whole: &Edition) -> bool {
        matches!(fate(p, whole), Fate::Goes { .. })
    }

    /// The owner's twelve albums that stood there twice (2026-12-22), by their shapes.
    #[test]
    fn a_piece_goes_into_the_full_edition_whatever_it_is_called() {
        let discs: Vec<_> = (1..=27).map(|n| (n, (n - 1) / 9 + 1, (n - 1) % 9 + 1)).collect();
        let cds = Edition { known: true, loose: false, ..edition(1, "Radical", &discs) };
        // Numbers that run on across the discs, all said to be on the third.
        assert!(goes(&edition(2, "Radical (Live)", &[(21, 3, 21), (24, 3, 24), (25, 3, 25)]), &cds));
        assert!(goes(
            &edition(2, "Fragile (Deluxe Edition)", &row(1, 5)),
            &edition(1, "Fragile (Super Deluxe)", &row(1, 12))
        ));
        assert!(goes(
            &edition(2, "Disintegration (Deluxe Edition)", &[(4, 1, 4)]),
            &edition(1, "Disintegration (Remastered)", &row(1, 12))
        ));
        assert!(goes(
            &edition(2, "Heavy Weather (Expanded Edition)", &[(1, 1, 1)]),
            &edition(1, "Heavy Weather", &row(1, 5))
        ));
        assert!(goes(
            &edition(2, "Transcendental Youth", &row(3, 9)),
            &edition(1, "Transcendental Youth", &row(1, 12))
        ));
    }

    #[test]
    fn an_edition_that_is_whole_or_has_a_song_of_its_own_stays() {
        let plain = edition(1, "Fragile", &row(1, 9));
        let deluxe = edition(2, "Fragile (Deluxe Edition)", &row(1, 12));
        assert!(!goes(&deluxe, &plain) && !goes(&plain, &deluxe), "both have all they should");
        assert!(goes(&edition(3, "Fragile", &row(1, 7)), &plain), "nothing says it is another one");
        let known = Edition { known: true, loose: false, ..plain.clone() };
        assert!(!goes(&known, &deluxe), "one MusicBrainz knows is one");
        // Ten of twelve, called something else: another edition.
        assert!(!goes(&edition(3, "Fragile (Remastered)", &row(1, 10)), &deluxe));
        // The bonus songs of the reissue are on no other edition.
        let extra = edition(3, "Revolución (Special Reissue)", &[(1, 1, 1), (2, 1, 2), (40, 2, 1), (41, 2, 2)]);
        assert!(!goes(&extra, &edition(1, "Revolución", &row(1, 13))));
        // Another mix is other recordings.
        assert!(!goes(&edition(3, "Court (Original Album Mix)", &row(11, 16)), &edition(1, "Court", &row(1, 5))));
        let barcoded = Edition { barcode: Some("1".into()), ..edition(3, "Fragile", &[(2, 1, 2)]) };
        assert!(!goes(&barcoded, &deluxe));
    }

    #[test]
    fn two_pieces_of_one_album_are_one_with_holes() {
        let (plain, more) = (edition(1, "Eve", &[(5, 1, 5)]), edition(2, "Eve (Expanded Edition)", &[(3, 1, 3)]));
        assert!(goes(&more, &plain) && !goes(&plain, &more), "into the plainer one, and once");
        assert!(!goes(&edition(2, "Eve (Expanded Edition)", &[(3, 1, 5)]), &plain), "two songs at one place");
        let single = edition(2, "Eve (Expanded Edition)", &[(3, 1, 1)]);
        assert!(!goes(&single, &plain), "a single has all its songs");
        // The song the album is named after, in a version of its own (2026-12-23).
        let mut version = edition(3, "Marea (Remastered 2018)", &[(9, 1, 9)]);
        let album = edition(1, "Marea", &[(1, 1, 1), (4, 1, 4)]);
        assert!(goes(&version, &album), "a song of the album called something else");
        version.songs[0].title = "marea".into();
        assert!(!goes(&version, &album));
    }

    #[test]
    fn a_stream_of_three_songs_in_a_row_is_no_song_of_its_own() {
        let cds = edition(1, "Radical", &row(1, 9));
        let mut part = edition(2, "Radical (Live)", &[(5, 1, 5), (99, 1, 1)]);
        part.songs[1] =
            OnIt { title: "song 2 end song 3 end".into(), ms: Some(189_000), streamed: true, ..part.songs[1].clone() };
        // 62 + 63 + 64 seconds.
        assert_eq!(fate(&part, &cds), Fate::Goes { confidence: PIECE, medleys: vec![(99, vec![2, 3, 4])] });
        part.songs[1].title = "something else".into();
        assert!(!goes(&part, &cds), "a length says nothing alone");
    }

    /// Files, end to end: nothing is lost, the songs of the other one become its songs' copies, and it
    /// is done once.
    #[tokio::test]
    async fn the_files_of_a_piece_are_further_copies() {
        for (part, releases) in
            [("Live in London (Live)", 1), ("Live in London (Deluxe Edition)", 1), ("Live in Paris", 2)]
        {
            let (store, _dir) = store().await;
            let numbered = |path: &str, album: &str, title: &str, n: u32, ms| {
                let mut f = kate(path, album, title, ms);
                f.tags.track = Some(n);
                f
            };
            for (n, title, ms) in
                [(1, "Cloudbusting", 309_000), (2, "The Big Sky", 280_000), (3, "Hello Earth", 370_000)]
            {
                add_file(&store, &numbered(&format!("CDs/L/{n}.flac"), "Live in London", title, n, ms)).await;
            }
            add_file(&store, &numbered("Sync/L/1.opus", part, "Cloudbusting - Live", 14, 309_500)).await;
            identify(&store).await;
            assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, releases, "{part}");
            assert_eq!(count(&store, "SELECT COUNT(*) FROM copy").await, 4, "{part}: no file is lost");
            assert_eq!(identify(&store).await, IdentifyReport::default(), "{part}: once");
        }
    }

    /// Undoing the merge of a piece gives its medley the number it had, and it is no medley any more.
    #[tokio::test]
    async fn an_undone_piece_has_its_medley_back_as_it_was() {
        let (store, _dir) = store().await;
        for (n, title) in [(1, "Cloudbusting"), (2, "The Big Sky")] {
            let mut f = kate(&format!("L/{n}.flac"), "Live in London", title, 300_000 + u64::from(n));
            f.tags.track = Some(n);
            add_file(&store, &f).await;
        }
        let mut f = kate("P/7.opus", "Live in Paris", "Cloudbusting The Big Sky", 600_000);
        f.tags.track = Some(7);
        add_file(&store, &f).await;
        let at = |n: i64| {
            let sql = "SELECT recording_id, release_id FROM track ORDER BY id LIMIT 1 OFFSET ?";
            sqlx::query_as::<_, (i64, i64)>(sql).bind(n).fetch_one(store.reader())
        };
        let ((first, into), (second, _), (medley, from)) =
            (at(0).await.unwrap(), at(1).await.unwrap(), at(2).await.unwrap());
        let mut tx = store.write().await.unwrap();
        let mut steps = Vec::new();
        tx.relate_medley(Id::from_raw(medley), &[first, second], &mut steps).await.unwrap();
        let why = Decision::by_rule(Vec::new(), PIECE);
        let event = tx.merge_after(MergeKind::Release, from, into, &why, steps).await.unwrap();
        tx.commit().await.unwrap();
        let (seven, related) = (
            "SELECT COUNT(*) FROM track WHERE position = 7 AND number = '7'",
            "SELECT COUNT(*) FROM recording_relation",
        );
        assert_eq!((count(&store, seven).await, count(&store, related).await), (0, 2));
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &crate::merge::Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!((count(&store, seven).await, count(&store, related).await), (1, 0));
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 2);
    }

    /// The owner's warning: the sessions play the album's songs live. Their songs are related, the
    /// albums are not one, whatever they share.
    #[tokio::test]
    async fn an_album_of_live_takes_never_joins_the_album_of_its_songs() {
        let (store, _dir) = store().await;
        for (n, title) in [(1, "Harlem Roulette"), (2, "Cry for Judas"), (3, "Lakeside View")] {
            let ms = 200_000 + u64::from(n) * 9_000;
            for (folder, album, more) in
                [("Y", "Transcendental Youth", 0), ("J", "The Jordan Lake Sessions: Volumes 3 and 4", 21_000)]
            {
                let mut f = kate(&format!("{folder}/{n}.flac"), album, title, ms + more);
                f.tags.track = Some(n);
                add_file(&store, &f).await;
            }
        }
        // One streamed song of a single volume beside the album of two volumes: two names, two albums.
        let mut f = kate("V/1.opus", "The Jordan Lake Sessions (Volume 3)", "Harlem Roulette", 230_000);
        f.tags.track = Some(1);
        add_file(&store, &f).await;
        identify(&store).await;
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release_group").await, 3);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 3);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 6, "the volume's song is the volumes' song");
        let related = "SELECT COUNT(*) FROM recording_relation WHERE kind = 'version_of'";
        assert_eq!(count(&store, related).await, 3, "each take points at its song");
    }
}
