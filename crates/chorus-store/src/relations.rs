//! How artists, recordings and works belong together, by MusicBrainz [G-018] [G-019]: `artist_relation`,
//! `recording_relation` and `recording_work`, only between things that are here, and who played, produced and wrote
//! a recording (`credit_role`, `composer.rs`). A record's statements replace the ones
//! it made before; what a person or chorus itself said stays. Whether a record was read is in `lookup_cache`
//! (`relations:artist:<mbid>`, `credits:<kind>:<mbid>` for the others: those read before the credits were asked for
//! are read again).

use std::collections::{HashMap, HashSet};

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use chorus_domain::key::{KeyKind, sort_key};
use chorus_domain::matching::title_key;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_metadata::relations::{ArtistTie, Credited, Performance, RecordingTie, Relations};
use serde_json::json;

use crate::{LookupAnswer, Result, Store, WriteTx};

const SOURCE: &str = "musicbrainz";

/// From, to, and how they belong together.
type SongTie = (i64, i64, String);
/// From, to, how, since when, until when, and what more.
type PeopleTie = (i64, i64, String, Option<String>, Option<String>, String);

fn key(kind: RecordKind, mbid: &str) -> String {
    let what = if kind == RecordKind::Artist { "relations" } else { "credits" };
    format!("{what}:{}:{mbid}", kind.as_str())
}

impl Store {
    /// Records whose relations weren't read, or not since `stale`: artists whose kept record is newer than the reading,
    /// albums with a song never asked about (one question for all its songs), then lone songs.
    pub async fn relations_to_read(
        &self,
        kind: RecordKind,
        now: UnixMs,
        stale: UnixMs,
        limit: u32,
    ) -> Result<Vec<RecordRef>> {
        const DUE: &str = "(c.query_key IS NULL OR c.looked_up_at < ?1 OR c.check_again_at <= ?2)";
        let sql = match kind {
            RecordKind::Artist => "SELECT a.mbid FROM artist a
                 JOIN source_record r ON r.source = 'musicbrainz' AND r.kind = 'artist' AND r.external_id = a.mbid
                 LEFT JOIN lookup_cache c ON c.source = 'musicbrainz' AND c.query_key = 'relations:artist:' || a.mbid
                 WHERE c.query_key IS NULL OR c.looked_up_at < r.fetched_at ORDER BY a.id LIMIT ?3"
                .to_owned(),
            RecordKind::Release => format!(
                "SELECT e.mbid FROM release e
                 LEFT JOIN lookup_cache c ON c.source = 'musicbrainz' AND c.query_key = 'credits:release:' || e.mbid
                 WHERE e.mbid IS NOT NULL AND {DUE} ORDER BY e.owned DESC, e.id LIMIT ?3"
            ),
            RecordKind::Recording => format!(
                "SELECT e.mbid FROM recording e
                 LEFT JOIN lookup_cache c ON c.source = 'musicbrainz' AND c.query_key = 'credits:recording:' || e.mbid
                 WHERE e.mbid IS NOT NULL AND e.hidden = 0 AND {DUE} ORDER BY e.owned DESC, e.id LIMIT ?3"
            ),
            _ => return Ok(Vec::new()),
        };
        let ids: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(stale.0)
            .bind(now.0)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?;
        Ok(ids.into_iter().filter_map(|id| RecordRef::new(Source::MusicBrainz, kind, id).ok()).collect())
    }
}

impl Store {
    /// MusicBrainz's ids of the works a recording performs.
    pub async fn work_ids(&self, recording: chorus_domain::id::RecordingId) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT w.mbid FROM recording_work r JOIN work w ON w.id = r.work_id
             WHERE r.recording_id = ? AND w.mbid IS NOT NULL ORDER BY w.id",
        )
        .bind(recording.raw())
        .fetch_all(self.reader())
        .await?)
    }
}

impl WriteTx {
    /// Keep what `of` says; `None`: the source knows no such record.
    pub async fn put_relations(&mut self, of: &RecordRef, said: Option<&Relations>) -> Result<()> {
        let answer = if said.is_some() { LookupAnswer::Linked } else { LookupAnswer::NotFound };
        self.put_lookup(Source::MusicBrainz, &key(of.kind, of.external_id()), answer).await?;
        let Some(said) = said else { return Ok(()) };
        if of.kind == RecordKind::Artist {
            return self.put_artist_ties(of.external_id(), &said.artists).await;
        }
        let mut here: HashMap<String, Vec<i64>> = HashMap::new();
        let mut before: Vec<(i64, String)> = Vec::new();
        let (mut untied, mut tied): (HashSet<SongTie>, HashSet<SongTie>) = Default::default();
        for mbid in &said.recordings {
            let rows = self.recordings_that_are(mbid).await?;
            for id in &rows {
                before.push((*id, self.works_and_people(*id).await?));
                untied.extend(
                    sqlx::query_as::<_, SongTie>(
                        "DELETE FROM recording_relation
                          WHERE source = 'musicbrainz' AND (from_recording = ?1 OR to_recording = ?1)
                         RETURNING from_recording, to_recording, kind",
                    )
                    .bind(id)
                    .fetch_all(self.conn())
                    .await?,
                );
                // Works come from MusicBrainz only.
                sqlx::query("DELETE FROM recording_work WHERE recording_id = ?1").bind(id).execute(self.conn()).await?;
            }
            let told: Vec<&Credited> = said.credits.iter().filter(|c| c.recording == *mbid).collect();
            for id in &rows {
                self.put_told_people(*id, &told).await?;
            }
            here.insert(mbid.clone(), rows);
            // A song on an album is read with it.
            self.put_lookup(Source::MusicBrainz, &key(RecordKind::Recording, mbid), LookupAnswer::Linked).await?;
        }
        for tie in &said.ties {
            self.put_recording_tie(tie, &mut tied).await?;
        }
        for p in &said.performances {
            let rows = here.get(&p.recording).cloned().unwrap_or_default();
            if !rows.is_empty() {
                self.put_performance(p, &rows).await?;
            }
        }
        // Read again and the same: no client has anything to fetch.
        for (id, was) in before {
            if self.works_and_people(id).await? != was {
                self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
            }
        }
        // Each one's page names the other, also when it no longer does.
        for (from, to, _) in untied.symmetric_difference(&tied) {
            for id in [*from, *to] {
                self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
            }
        }
        Ok(())
    }

    /// A recording's link was lifted: what MusicBrainz said of the record isn't said of the song. The record is read
    /// again if it is linked once more.
    pub(crate) async fn drop_relations(&mut self, recording: i64, mbid: &str) -> Result<()> {
        for sql in [
            "DELETE FROM recording_relation WHERE source = 'musicbrainz' AND (from_recording = ?1 OR to_recording = ?1)",
            "DELETE FROM recording_work WHERE recording_id = ?1",
            "DELETE FROM credit_role WHERE recording_id = ?1 AND source = 'musicbrainz'",
        ] {
            sqlx::query(sql).bind(recording).execute(self.conn()).await?;
        }
        sqlx::query("DELETE FROM lookup_cache WHERE source = 'musicbrainz' AND query_key = ?")
            .bind(key(RecordKind::Recording, mbid))
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// What MusicBrainz says of a song by itself, to compare: the works it performs and who is credited.
    async fn works_and_people(&mut self, recording: i64) -> Result<String> {
        Ok(sqlx::query_scalar(
            "SELECT json_array(
                (SELECT json_group_array(json_array(w.work_id, w.kind, w.attributes, a.text) ORDER BY w.work_id, a.text)
                   FROM recording_work w LEFT JOIN work_alias a ON a.work_id = w.work_id WHERE w.recording_id = ?1),
                (SELECT json_group_array(json_array(artist_id, role, attributes, credited_as) ORDER BY id)
                   FROM credit_role WHERE recording_id = ?1 AND source = 'musicbrainz'))",
        )
        .bind(recording)
        .fetch_one(self.conn())
        .await?)
    }

    /// The rows that are this MusicBrainz recording.
    async fn recordings_that_are(&mut self, mbid: &str) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM recording WHERE mbid = ?1
             UNION SELECT recording_id FROM source_link WHERE recording_id IS NOT NULL AND source = 'musicbrainz'
                     AND kind = 'recording' AND external_id = ?1 AND state = 'linked'",
        )
        .bind(mbid)
        .fetch_all(self.conn())
        .await?)
    }

    async fn put_artist_ties(&mut self, mbid: &str, ties: &[ArtistTie]) -> Result<()> {
        const ARTIST: &str = "SELECT id FROM artist WHERE mbid = ?";
        let Some(us) = sqlx::query_scalar::<_, i64>(ARTIST).bind(mbid).fetch_optional(self.conn()).await? else {
            return Ok(());
        };
        let before: HashSet<PeopleTie> = sqlx::query_as(
            "DELETE FROM artist_relation WHERE source = 'musicbrainz' AND (from_artist = ?1 OR to_artist = ?1)
             RETURNING from_artist, to_artist, kind, begin_date, end_date, attributes",
        )
        .bind(us)
        .fetch_all(self.conn())
        .await?
        .into_iter()
        .collect();
        let mut after: HashSet<PeopleTie> = HashSet::new();
        for t in ties {
            let other = sqlx::query_scalar::<_, i64>(ARTIST).bind(&t.other).fetch_optional(self.conn()).await?;
            let Some(other) = other.filter(|o| *o != us) else { continue };
            let (from, to) = if t.outgoing { (us, other) } else { (other, us) };
            let original = t.attributes.iter().any(|a| a == "original");
            let instruments: Vec<&String> = t
                .attributes
                .iter()
                .filter(|a| !["original", "additional", "eponymous", "minor"].contains(&a.as_str()))
                .collect();
            // Somebody who left and came back is two statements there and one here: the first.
            let new: Option<PeopleTie> = sqlx::query_as(
                "INSERT OR IGNORE INTO artist_relation (from_artist, to_artist, kind, begin_date, end_date, attributes, source)
                 VALUES (?, ?, ?, ?, ?, ?, ?)
                 RETURNING from_artist, to_artist, kind, begin_date, end_date, attributes",
            )
            .bind(from)
            .bind(to)
            .bind(t.kind)
            .bind(&t.begin)
            .bind(&t.end)
            .bind(json!({"instruments": instruments, "original": original}).to_string())
            .bind(SOURCE)
            .fetch_optional(self.conn())
            .await?;
            after.extend(new);
        }
        for (from, to, ..) in before.symmetric_difference(&after) {
            for id in [*from, *to] {
                self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
            }
        }
        Ok(())
    }

    /// Keep `tie` between the rows that are its songs; what was added goes into `tied`.
    async fn put_recording_tie(&mut self, tie: &RecordingTie, tied: &mut HashSet<SongTie>) -> Result<()> {
        for from in self.recordings_that_are(&tie.from).await? {
            for to in self.recordings_that_are(&tie.to).await? {
                if from == to {
                    continue;
                }
                let new: Option<SongTie> = sqlx::query_as(
                    "INSERT OR IGNORE INTO recording_relation (from_recording, to_recording, kind, source, confidence)
                     VALUES (?, ?, ?, ?, 1.0) RETURNING from_recording, to_recording, kind",
                )
                .bind(from)
                .bind(to)
                .bind(tie.kind)
                .bind(SOURCE)
                .fetch_optional(self.conn())
                .await?;
                tied.extend(new);
            }
        }
        Ok(())
    }

    async fn put_performance(&mut self, p: &Performance, recordings: &[i64]) -> Result<()> {
        let now = self.now().0;
        let work: i64 = sqlx::query_scalar(
            "INSERT INTO work (uuid, mbid, kind, created_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (mbid) DO UPDATE SET kind = coalesce(excluded.kind, kind) RETURNING id",
        )
        .bind(crate::library::public_id())
        .bind(&p.work)
        .bind(&p.work_kind)
        .bind(now)
        .fetch_one(self.conn())
        .await?;
        let title = p.title.trim();
        if !title.is_empty() {
            sqlx::query("DELETE FROM work_alias WHERE work_id = ? AND source = 'musicbrainz'")
                .bind(work)
                .execute(self.conn())
                .await?;
            sqlx::query(
                "INSERT OR IGNORE INTO work_alias (work_id, text, key, sort_key, source, is_primary)
                 VALUES (?, ?, ?, ?, 'musicbrainz', 1)",
            )
            .bind(work)
            .bind(title)
            .bind(title_key(title))
            .bind(sort_key(title, KeyKind::Text))
            .execute(self.conn())
            .await?;
        }
        let how = json!({"live": p.live, "cover": p.cover, "instrumental": p.instrumental}).to_string();
        for id in recordings {
            sqlx::query(
                "INSERT OR IGNORE INTO recording_work (recording_id, work_id, kind, attributes) VALUES (?, ?, ?, ?)",
            )
            .bind(id)
            .bind(work)
            .bind(p.kind)
            .bind(&how)
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::catalog::{CreditRole, FactSource, HiddenRows};
    use chorus_domain::id::RecordingId;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};

    const SONG: &str = "44444444-4444-4444-8444-444444444444";
    const PLAYER: &str = "11111111-1111-4111-8111-111111111111";
    const OTHER: &str = "22222222-2222-4222-8222-222222222222";

    fn did(artist: &str, name: &str, role: CreditRole, what: &[&str]) -> Credited {
        Credited {
            recording: SONG.into(),
            artist: artist.into(),
            name: name.into(),
            credited_as: None,
            role,
            what: what.iter().map(|w| (*w).to_owned()).collect(),
        }
    }

    fn said(credits: Vec<Credited>) -> Relations {
        Relations { recordings: vec![SONG.into()], credits, ..Relations::default() }
    }

    async fn tell(store: &Store, said: &Relations) {
        let of = RecordRef::new(Source::MusicBrainz, RecordKind::Recording, SONG).unwrap();
        let mut tx = store.write().await.unwrap();
        tx.put_relations(&of, Some(said)).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// Role, name, what more, and who says so.
    async fn people(store: &Store, song: RecordingId) -> Vec<(CreditRole, String, String, FactSource)> {
        let detail = store.recording_detail(song, HiddenRows::Exclude).await.unwrap().unwrap();
        detail.roles.into_iter().map(|r| (r.role, r.name, r.what.join(", "), r.source)).collect()
    }

    /// A song MusicBrainz knows, whose file names its producer and its writer.
    async fn known_song(store: &Store) -> RecordingId {
        let mut f = file("a/1.opus", "Archangel", 1, Codec::Opus);
        f.tags.people = vec![(CreditRole::Producer, artist("Zoe Hill")), (CreditRole::Writer, artist("Will Bevan"))];
        let (song, _) = add_file(store, &f).await;
        sqlx::query("UPDATE recording SET mbid = ?").bind(SONG).execute(&store.writer).await.unwrap();
        song
    }

    #[tokio::test]
    async fn a_song_names_the_works_it_performs() {
        let (store, _dir) = store().await;
        let song = known_song(&store).await;
        assert_eq!(store.work_ids(song).await.unwrap(), Vec::<String>::new());
        let performed = Performance {
            recording: SONG.into(),
            work: OTHER.into(),
            title: "Archangel".into(),
            work_kind: None,
            kind: "performance",
            live: false,
            cover: false,
            instrumental: false,
        };
        tell(&store, &Relations { performances: vec![performed], ..said(Vec::new()) }).await;
        assert_eq!(store.work_ids(song).await.unwrap(), [OTHER]);
    }

    #[tokio::test]
    async fn who_played_and_wrote_a_song_stands_beside_what_its_file_says() {
        let (store, _dir) = store().await;
        let song = known_song(&store).await;
        let from = [FactSource::FileTag, FactSource::MusicBrainz];
        let told = said(vec![
            did(PLAYER, "Ann Lee", CreditRole::Performer, &["guitar"]),
            did(PLAYER, "Ann Lee", CreditRole::Performer, &["guitar", "lead vocals"]),
            did(OTHER, "Zoe Hill", CreditRole::Producer, &["additional"]),
        ]);
        tell(&store, &told).await;
        let both = [
            (CreditRole::Performer, "Ann Lee".to_owned(), "guitar, lead vocals".to_owned(), from[1]),
            (CreditRole::Producer, "Zoe Hill".to_owned(), "additional".to_owned(), from[0]),
            (CreditRole::Writer, "Will Bevan".to_owned(), String::new(), from[0]),
        ];
        assert_eq!(people(&store, song).await, both, "nobody twice");
        tell(&store, &told).await;
        assert_eq!(people(&store, song).await, both, "read again: the same");
        let artists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM artist").fetch_one(store.reader()).await.unwrap();
        assert_eq!(artists, 4, "Burial, the two of the file, and one new");
        // Those are no artists of the library, and nobody's name goes into a file for it.
        assert_eq!(store.artists().await.unwrap().len(), 1);
        let file: i64 = sqlx::query_scalar("SELECT id FROM file").fetch_one(store.reader()).await.unwrap();
        let tags = store.library_tags(file).await.unwrap().unwrap();
        assert_eq!(tags.named(CreditRole::Performer).count(), 0);

        let made = said(vec![did(OTHER, "Will Bevan", CreditRole::Composer, &[])]);
        tell(&store, &made).await;
        let now: Vec<_> = people(&store, song).await.into_iter().map(|(role, name, ..)| (role, name)).collect();
        assert_eq!(
            now,
            [(CreditRole::Composer, "Will Bevan".to_owned()), (CreditRole::Producer, "Zoe Hill".to_owned())],
            "what it no longer says is gone; a composer isn't also the writer"
        );
    }

    /// A name alone doesn't make a producer the artist of that name who is here.
    #[tokio::test]
    async fn a_name_that_an_artist_here_has_is_only_theirs_on_their_own_song() {
        let (store, _dir) = store().await;
        let song = known_song(&store).await;
        let mut other = file("b/1.opus", "Else", 1, Codec::Opus);
        other.tags.artists = vec![artist("Sam Dell")];
        other.tags.album_artists = other.tags.artists.clone();
        other.tags.album = "Else".into();
        add_file(&store, &other).await;
        tell(
            &store,
            &said(vec![
                did(PLAYER, "Sam Dell", CreditRole::Mixer, &[]),
                did(OTHER, "Burial", CreditRole::Performer, &["piano"]),
            ]),
        )
        .await;
        let named: Vec<String> = people(&store, song).await.into_iter().map(|(_, name, ..)| name).collect();
        assert_eq!(named, ["Burial", "Zoe Hill", "Will Bevan"], "no mixer: which Sam Dell isn't known");
        sqlx::query(
            "UPDATE artist SET mbid = ? WHERE id = (SELECT artist_id FROM artist_alias WHERE text = 'Sam Dell')",
        )
        .bind(PLAYER)
        .execute(&store.writer)
        .await
        .unwrap();
        tell(&store, &said(vec![did(PLAYER, "Samuel Dell", CreditRole::Mixer, &[])])).await;
        let mixer = people(&store, song).await.into_iter().find(|(role, ..)| *role == CreditRole::Mixer);
        assert_eq!(mixer.map(|(_, name, ..)| name).as_deref(), Some("Sam Dell"), "by the id, whatever the name");
    }

    /// Songs read before credits were asked for are asked about once more; a lifted match takes its credits along.
    #[tokio::test]
    async fn credits_are_read_once_and_go_with_the_match() {
        let (store, _dir) = store().await;
        let song = known_song(&store).await;
        let mut tx = store.write().await.unwrap();
        let before = format!("relations:recording:{SONG}");
        tx.put_lookup(Source::MusicBrainz, &before, LookupAnswer::Linked).await.unwrap();
        tx.commit().await.unwrap();
        let due = async || store.relations_to_read(RecordKind::Recording, crate::now(), UnixMs(0), 9).await.unwrap();
        assert_eq!(due().await.len(), 1);
        tell(&store, &said(vec![did(PLAYER, "Ann Lee", CreditRole::Performer, &[])])).await;
        assert_eq!(due().await, []);
        let mut tx = store.write().await.unwrap();
        tx.drop_relations(song.raw(), SONG).await.unwrap();
        tx.commit().await.unwrap();
        assert!(people(&store, song).await.iter().all(|(.., from)| *from == FactSource::FileTag));
        assert_eq!(due().await.len(), 1, "read again when it is linked again");
    }

    /// The songs or artists that clients are told of after `since`, and the newest change.
    async fn told_after(store: &Store, since: i64) -> (HashSet<i64>, i64) {
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT seq, json_extract(body, '$.id') FROM change WHERE seq > ? AND entity IN ('recording', 'artist')",
        )
        .bind(since)
        .fetch_all(store.reader())
        .await
        .unwrap();
        (rows.iter().map(|r| r.1).collect(), rows.iter().map(|r| r.0).max().unwrap_or(since))
    }

    /// Everything is read again twice a year: each phone fetched every song and artist anew for it.
    #[tokio::test]
    async fn clients_hear_of_a_reading_only_when_it_says_something_else() {
        let (store, _dir) = store().await;
        let song = known_song(&store).await.raw();
        let (other, _) = add_file(&store, &file("b/1.opus", "Untrue", 2, Codec::Opus)).await;
        sqlx::query("UPDATE recording SET mbid = ? WHERE id = ?")
            .bind(OTHER)
            .bind(other.raw())
            .execute(&store.writer)
            .await
            .unwrap();
        let mut told = said(vec![did(PLAYER, "Ann Lee", CreditRole::Performer, &["guitar"])]);
        told.ties = vec![RecordingTie { from: SONG.into(), to: OTHER.into(), kind: "remix_of" }];
        told.performances = vec![Performance {
            recording: SONG.into(),
            work: PLAYER.into(),
            title: "Archangel".into(),
            work_kind: None,
            kind: "performance",
            live: false,
            cover: false,
            instrumental: false,
        }];
        let (_, start) = told_after(&store, 0).await;
        tell(&store, &told).await;
        let (ids, seq) = told_after(&store, start).await;
        assert!(ids.contains(&song) && ids.contains(&other.raw()), "both songs' pages are new");
        tell(&store, &told).await;
        assert_eq!(told_after(&store, seq).await, (HashSet::new(), seq), "the same again");
        told.performances[0].title = "Archangel (theme)".into();
        tell(&store, &told).await;
        let (ids, seq) = told_after(&store, seq).await;
        assert_eq!(ids, HashSet::from([song]), "its work has another name");
        told.ties.clear();
        tell(&store, &told).await;
        assert_eq!(told_after(&store, seq).await.0, HashSet::from([song, other.raw()]), "neither names the other");
    }

    #[tokio::test]
    async fn clients_hear_of_a_band_only_when_its_members_change() {
        let (store, _dir) = store().await;
        known_song(&store).await;
        for (id, name) in [(PLAYER, "Zoe Hill"), (OTHER, "Will Bevan")] {
            sqlx::query("UPDATE artist SET mbid = ? WHERE id = (SELECT artist_id FROM artist_alias WHERE text = ?)")
                .bind(id)
                .bind(name)
                .execute(&store.writer)
                .await
                .unwrap();
        }
        let read = async |end: Option<&str>| {
            let of = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, PLAYER).unwrap();
            let tie = ArtistTie {
                other: OTHER.into(),
                outgoing: true,
                kind: "member_of",
                begin: Some("1999".into()),
                end: end.map(Into::into),
                attributes: vec!["guitar".into()],
            };
            let mut tx = store.write().await.unwrap();
            tx.put_relations(&of, Some(&Relations { artists: vec![tie], ..Relations::default() })).await.unwrap();
            tx.commit().await.unwrap();
        };
        let (_, start) = told_after(&store, 0).await;
        read(None).await;
        let (both, seq) = told_after(&store, start).await;
        assert_eq!(both.len(), 2);
        read(None).await;
        assert_eq!(told_after(&store, seq).await, (HashSet::new(), seq), "the same again");
        read(Some("2004")).await;
        assert_eq!(told_after(&store, seq).await.0, both, "one left the band");
    }
}
