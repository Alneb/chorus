//! Another album of the same artist with the same name as one of ours (owner, 2026-12-23: a band's streamed
//! album stood mixed with their first one, both called like the band).
//!
//! * A stream of it gets a release of its own, which its other songs find ([`WriteTx::release_of_stream`]).
//!   A fuller edition of our album, which shares its songs, still joins it.
//! * An album called like its artist has a name that says only who plays: there a song the list kept of
//!   ours lacks goes to the other one too, although its row had no number to clash with a file's
//!   (most rows of a search have none).
//! * The files of a second album called like its artist, of another year, are an album too
//!   ([`WriteTx::release_of_file`]).
//! * Where the two are mixed already, a provider's listing of the streams' album tells: when it has them and
//!   hardly any song of ours, they leave ([`WriteTx::part_album`]), as one undoable event.
//! * What was asked is kept in `match_label`: no listing is asked for twice, and nothing is parted again
//!   after somebody took it back.

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_domain::title::is_self_titled;
use serde_json::json;

use crate::album_list::{ListedSong, Row, same_title, single};
use crate::library::{TagArtist, TagFacts, release_key};
use crate::merge::{Actor, Decision};
use crate::{Result, Store, WriteTx};

/// After the key of an album of ours: the streamed album with its artist and name, but other songs.
const NAMESAKE: &str = "\u{1f}other";
/// `match_label.kind` of the listings asked for.
const ASKED: &str = "namesake";

/// An album of ours where a stream stands at the place of a file with another title, or, when it is called
/// like its artist, without a place and missing from the list kept of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixedAlbum {
    pub release: Id<Release>,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    /// The provider of such a stream.
    pub provider: String,
    /// The provider's albums asked for already.
    pub asked: Vec<String>,
}

/// Whether one of the files is this song.
fn ours(rows: &[Row], title: &str) -> bool {
    rows.iter().any(|r| r.filed && same_title(&r.title, title))
}

/// Whether one of the files stands at this place.
fn is_held(rows: &[Row], disc: Option<u32>, number: Option<u32>) -> bool {
    let (disc, number) = (i64::from(disc.unwrap_or(1)), number.map(i64::from));
    number.is_some() && rows.iter().any(|r| r.filed && r.disc == disc && r.position == number)
}

/// Whether the name of the album says only who plays.
fn is_named_by_artist(facts: &TagFacts) -> bool {
    facts.album_artists.first().is_some_and(|a| is_self_titled(&facts.album, &a.name))
}

/// Whether an album with these `songs` is another one than that of the files in `rows`: it has few of
/// theirs, and more others.
fn is_another(rows: &[Row], songs: &[&str]) -> bool {
    let files = rows.iter().filter(|r| r.filed).count();
    let shared = rows.iter().filter(|r| r.filed && songs.iter().any(|s| same_title(s, &r.title))).count();
    shared * 2 < files && shared * 2 < songs.len().saturating_sub(shared)
}

/// The streamed songs at the places of files with other titles, which no list of the album has. One alone may be
/// another version of the file's song.
fn clashing<'r>(rows: &'r [Row], kept: &[ListedSong]) -> Vec<&'r str> {
    let held = |r: &Row| rows.iter().any(|f| f.filed && f.disc == r.disc && f.position == r.position);
    let strange = rows.iter().filter(|r| r.loose && r.position.is_some() && held(r) && !ours(rows, &r.title));
    let songs: Vec<&str> =
        strange.map(|r| r.title.as_str()).filter(|t| !kept.iter().any(|k| same_title(&k.title, t))).collect();
    if songs.len() > 1 { songs } else { Vec::new() }
}

impl Store {
    /// The albums to ask a listing for ([`WriteTx::part_album`]).
    pub async fn mixed_albums(&self) -> Result<Vec<MixedAlbum>> {
        type Found = (i64, String, String, Option<i32>, String, String);
        let rows: Vec<Found> = sqlx::query_as(
            "SELECT r.id, n.text, p.credited_as, r.date_year, MIN(c.provider),
                    (SELECT json_group_array(json_extract(l.subjects, '$[1]')) FROM match_label l
                      WHERE l.kind = ?1 AND json_extract(l.subjects, '$[0]') = r.uuid)
             FROM release r JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
             JOIN artist_credit_part p ON p.credit_id = r.credit_id AND p.position = 0
             JOIN track t ON t.release_id = r.id JOIN copy c ON c.track_id = t.id AND c.kind = 'remote'
             WHERE r.owned = 1 AND r.hidden = 0
               AND (EXISTS (SELECT 1 FROM track o JOIN copy f ON f.track_id = o.id AND f.kind <> 'remote'
                             WHERE o.medium_id = t.medium_id AND o.position = t.position AND o.title <> t.title)
                 OR t.position IS NULL AND t.number IS NULL AND lower(n.text) = lower(p.credited_as)
                   AND EXISTS (SELECT 1 FROM album_list k WHERE k.release_id = r.id AND k.songs IS NOT NULL)
                   AND NOT EXISTS (SELECT 1 FROM album_list k, json_each(k.songs) s
                                    WHERE k.release_id = r.id AND lower(json_extract(s.value, '$.title')) = lower(t.title)))
               AND NOT EXISTS (SELECT 1 FROM copy f WHERE f.track_id = t.id AND f.kind <> 'remote')
             GROUP BY r.id ORDER BY r.id",
        )
        .bind(ASKED)
        .fetch_all(self.reader())
        .await?;
        let read = |(release, title, artist, year, provider, asked): Found| {
            // One without a name says that it is settled.
            let asked: Vec<Option<String>> = serde_json::from_str(&asked).unwrap_or_default();
            let asked = asked.into_iter().collect::<Option<Vec<String>>>()?;
            Some(MixedAlbum { release: Id::from_raw(release), title, artist, year, provider, asked })
        };
        Ok(rows.into_iter().filter_map(read).collect())
    }
}

impl WriteTx {
    /// The release a stream of an album belongs on: the one of its name, unless that is another album of
    /// ours. It is when a file of another title holds the stream's place, or an album called like its artist
    /// has a kept list without the song, and nothing says that it is a fuller edition: `songs` (the titles of
    /// the stream's album), the list kept of ours, or most of our songs streaming there too. Once there is such a
    /// second release, the album's other songs go to it as well.
    pub(crate) async fn release_of_stream(
        &mut self,
        s: &crate::NewStream,
        facts: &TagFacts,
        songs: &[&str],
    ) -> Result<Id<Release>> {
        let release = self.resolve_release(facts, None, release_key(facts)).await?;
        if s.album.is_none() {
            return Ok(release);
        }
        let rows = self.rows_to_number(release.raw()).await?;
        if !rows.iter().any(|r| r.filed) || ours(&rows, &s.title) || (!songs.is_empty() && !is_another(&rows, songs)) {
            return Ok(release);
        }
        let kept = self.kept_list(release).await?;
        let list_is_ours = kept.iter().any(|k| ours(&rows, &k.title));
        if list_is_ours && kept.iter().any(|k| same_title(&k.title, &s.title)) {
            return Ok(release);
        }
        if let Some(other) = self.namesake(release).await? {
            return Ok(other);
        }
        let unlisted = list_is_ours && is_named_by_artist(facts);
        let clashes = is_held(&rows, s.place.disc, s.place.number) || unlisted;
        if !clashes || songs.is_empty() && self.mostly_streams(release, Some(s.stream.provider().as_str())).await? {
            return Ok(release);
        }
        self.make_namesake(release, facts).await
    }

    /// The release the files of an album belong on, given the one of its name. Two albums called like their
    /// artist are told apart by their year: one of another year whose place is held by a file of another title
    /// begins the second album, and its other songs follow it there.
    pub(crate) async fn release_of_file(&mut self, release: Id<Release>, facts: &TagFacts) -> Result<Id<Release>> {
        let year = facts.edition.date.map(|d| i64::from(d.year()));
        let Some(year) = year.filter(|_| is_named_by_artist(facts)) else { return Ok(release) };
        let key = release_key(facts);
        // Found by an id, a folder or by hand: that says more than the name.
        let here: Option<Option<i64>> =
            sqlx::query_scalar("SELECT date_year FROM release WHERE id = ? AND tag_key = ? AND ? IS NULL")
                .bind(release.raw())
                .bind(&key)
                .bind(facts.release_mbid.map(|m| m.to_string()))
                .fetch_optional(self.conn())
                .await?;
        if here.flatten().is_none_or(|y| y == year) {
            return Ok(release);
        }
        let rows = self.rows_to_number(release.raw()).await?;
        if ours(&rows, &facts.title) {
            return Ok(release);
        }
        if let Some(other) = self.namesake(release).await? {
            return Ok(other);
        }
        if is_held(&rows, facts.disc, facts.track) { self.make_namesake(release, facts).await } else { Ok(release) }
    }

    /// The songs of the list kept of `release`, if there is one.
    async fn kept_list(&mut self, release: Id<Release>) -> Result<Vec<ListedSong>> {
        let kept: Option<String> = sqlx::query_scalar("SELECT songs FROM album_list WHERE release_id = ?")
            .bind(release.raw())
            .fetch_optional(self.conn())
            .await?
            .flatten();
        Ok(kept.and_then(|k| serde_json::from_str(&k).ok()).unwrap_or_default())
    }

    /// Whether at least half the files' songs on `release` have a stream of `provider` too (`None`: of any): that has
    /// the album as well, and one of its songs that is not here is from a fuller edition.
    async fn mostly_streams(&mut self, release: Id<Release>, provider: Option<&str>) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT 2 * COUNT(DISTINCT c.track_id) >= COUNT(DISTINCT t.id) FROM track t
               JOIN copy f ON f.track_id = t.id AND f.kind <> 'remote'
               LEFT JOIN copy c ON c.track_id = t.id AND c.kind = 'remote' AND (?2 IS NULL OR c.provider = ?2)
              WHERE t.release_id = ?1",
        )
        .bind(release.raw())
        .bind(provider)
        .fetch_one(self.conn())
        .await?)
    }

    /// The other album of the same artist and name as `release`, which is only streamed.
    async fn namesake(&mut self, release: Id<Release>) -> Result<Option<Id<Release>>> {
        let id: Option<i64> = sqlx::query_scalar(
            "SELECT o.id FROM release r JOIN release o ON o.tag_key = r.tag_key || ?2 WHERE r.id = ?1",
        )
        .bind(release.raw())
        .bind(NAMESAKE)
        .fetch_optional(self.conn())
        .await?;
        Ok(id.map(Id::from_raw))
    }

    /// Make it, and never take the two for editions of one album.
    async fn make_namesake(&mut self, release: Id<Release>, facts: &TagFacts) -> Result<Id<Release>> {
        let key: Option<String> = sqlx::query_scalar("SELECT tag_key FROM release WHERE id = ?")
            .bind(release.raw())
            .fetch_one(self.conn())
            .await?;
        let Some(key) = key else { return Ok(release) };
        let other = self.resolve_release(facts, None, format!("{key}{NAMESAKE}")).await?;
        let groups: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT g.uuid FROM release_group g JOIN release r ON r.release_group_id = g.id WHERE r.id IN (?, ?)",
        )
        .bind(release.raw())
        .bind(other.raw())
        .fetch_all(self.conn())
        .await?;
        if let [a, b] = groups.as_slice() {
            sqlx::query(
                "INSERT INTO match_label (kind, subjects, features, label, source, created_at) VALUES ('merge_release_group', ?, '[]', 0, 'holdout', ?)",
            )
            .bind(crate::identify::subjects(a, b))
            .bind(self.now().0)
            .execute(self.conn())
            .await?;
        }
        Ok(other)
    }

    /// `album` of a provider, with these `songs`, was asked for because of the streams that stand on
    /// `release` beside its files. When they are its songs and ours hardly are, they go to a release of
    /// their own. Returns how many left. `None`: there is no album left to ask for, and what stands at the places of
    /// our files goes by the rule for a stream that comes now ([`Self::release_of_stream`]).
    pub async fn part_album(&mut self, release: Id<Release>, album: Option<(&str, &[&str])>) -> Result<u32> {
        let rows = self.rows_to_number(release.raw()).await?;
        let kept = self.kept_list(release).await?;
        let clashing = match album {
            None if !self.mostly_streams(release, None).await? => clashing(&rows, &kept),
            _ => Vec::new(),
        };
        let songs = album.map_or(&clashing[..], |a| a.1);
        // One without a number may be a song of ours that both albums have.
        let listed = |r: &Row| kept.iter().any(|k| same_title(&k.title, &r.title));
        let away: Vec<&Row> = rows
            .iter()
            .filter(|r| r.loose && (r.is_numbered() || !listed(r)) && songs.iter().any(|s| same_title(s, &r.title)))
            .filter(|r| !ours(&rows, &r.title))
            .collect();
        // Settled: nothing left to ask, or this is the album they are from, whichever that is.
        self.note_asked(release, album.map(|a| a.0).filter(|_| away.is_empty())).await?;
        if away.is_empty() || !is_another(&rows, songs) {
            return Ok(0);
        }
        let other = if let Some(other) = self.namesake(release).await? {
            other
        } else {
            let facts = self.facts_of_namesake(release).await?;
            self.make_namesake(release, &facts).await?
        };
        if other == release {
            return Ok(0);
        }
        let (mut steps, mut left) = (Vec::new(), 0);
        for r in away {
            if self.stands_on(r, other, u32::try_from(r.disc).unwrap_or(1), &mut steps).await? {
                self.record(Change::Assets { recording: Id::from_raw(r.recording) });
                left += 1;
            }
        }
        for disc in rows.iter().map(|r| r.medium).collect::<std::collections::BTreeSet<_>>() {
            self.drop_empty_disc(disc, &mut steps).await?;
        }
        let why = Decision { actor: Actor::Auto, evidence: Vec::new(), confidence: None, scorer: None, features: None };
        let payload = json!({"entity": "release", "id": release.raw(), "field": "numbers", "numbered": 0, "moved": left,
            "unknown": 0, "from": album.map(|a| a.0)});
        let undo = serde_json::to_string(&steps).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        self.write_event(&crate::library::public_id(), "set_override", &why.actor, &payload, &why, Some(&undo)).await?;
        for id in [release, other] {
            self.record(Change::Release { id, op: Op::Upsert });
        }
        self.settle_library().await?;
        Ok(left)
    }

    /// Remember that `album` was asked for because of `release`, or (`None`) that nothing is to be asked.
    async fn note_asked(&mut self, release: Id<Release>, album: Option<&str>) -> Result<()> {
        let uuid: String = sqlx::query_scalar("SELECT uuid FROM release WHERE id = ?")
            .bind(release.raw())
            .fetch_one(self.conn())
            .await?;
        let asked = album.map_or_else(|| json!([uuid]), |album| json!([uuid, album]));
        sqlx::query(
            "INSERT INTO match_label (kind, subjects, features, label, source, created_at) VALUES (?, ?, '[]', 0, 'holdout', ?)",
        )
        .bind(ASKED)
        .bind(asked.to_string())
        .bind(self.now().0)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    async fn facts_of_namesake(&mut self, release: Id<Release>) -> Result<TagFacts> {
        let title: String =
            sqlx::query_scalar("SELECT text FROM release_alias WHERE release_id = ? AND is_primary = 1")
                .bind(release.raw())
                .fetch_one(self.conn())
                .await?;
        let parts: Vec<(String, String)> = sqlx::query_as(
            "SELECT p.credited_as, p.join_phrase FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
             WHERE r.id = ? ORDER BY p.position",
        )
        .bind(release.raw())
        .fetch_all(self.conn())
        .await?;
        let artists: Vec<TagArtist> =
            parts.into_iter().map(|(name, join)| TagArtist { name, join, mbid: None }).collect();
        let mut facts = TagFacts { album_artists: artists.clone(), ..single(&title, artists) };
        facts.edition.primary_type = None;
        Ok(facts)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::stream::{ProviderId, StreamRef};
    use chorus_domain::time::DurationMs;

    use super::*;
    use crate::Materialised;
    use crate::identify::tests::{count, identify};
    use crate::testutil::{add_file, artist, file, store};

    const OURS: [&str; 8] = [
        "Lord Of Light",
        "Higher Into The Fire",
        "The Silver Eel",
        "Lady Wolf",
        "Get Drunk On Love",
        "Morrow",
        "Hell's Gate",
        "You Are My Sunshine",
    ];
    const THEIRS: [&str; 5] =
        ["Sweet Daisy", "Livin on the Mountain", "Same Brain/Going up", "Organoid Intelligence", "Rivers"];

    fn stream(n: u32, title: &str) -> crate::NewStream {
        let key = format!("{:a<9}{n:02}", title.chars().filter(char::is_ascii_alphabetic).take(9).collect::<String>());
        crate::NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, &key).unwrap(),
            title: title.into(),
            artists: vec![artist("Still Fools")],
            album: Some("Still Fools".into()),
            year: Some(2024),
            duration: Some(DurationMs(201_000)),
            place: crate::TrackPlace { disc: Some(1), number: Some(n) },
            explicit: false,
        }
    }

    async fn take(store: &Store, s: &crate::NewStream) -> Materialised {
        let mut tx = store.write().await.unwrap();
        let m = tx.materialise_stream(s).await.unwrap();
        tx.commit().await.unwrap();
        m
    }

    /// A stream of an album called Untrue, at its place.
    fn listed(n: u32, title: &str) -> crate::NewStream {
        crate::NewStream { artists: vec![artist("Burial")], album: Some("Untrue".into()), ..stream(n, title) }
    }

    async fn album_of(store: &Store, m: Materialised) -> Id<Release> {
        store.track(m.track).await.unwrap().unwrap().album_id
    }

    /// Two files of an album called Untrue.
    async fn untrue() -> (Store, tempfile::TempDir, Id<Release>) {
        let (store, dir) = store().await;
        let (_, ours) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        add_file(&store, &file("a/2.mp3", "Near Dark", 2, Codec::Mp3)).await;
        let ours = store.track(ours).await.unwrap().unwrap().album_id;
        (store, dir, ours)
    }

    /// Save a whole album: its songs come as streams, each at its place.
    async fn save(store: &Store, songs: &[&str]) -> Vec<Materialised> {
        let mut tx = store.write().await.unwrap();
        let mut all = Vec::new();
        for (n, title) in (1..).zip(songs) {
            all.push(tx.materialise_listed(&listed(n, title), songs).await.unwrap());
        }
        tx.commit().await.unwrap();
        all
    }

    /// The owned album; its first song streams too.
    async fn owned() -> (Store, tempfile::TempDir, Id<Release>) {
        let (store, dir) = store().await;
        for (n, title) in (1..).zip(OURS) {
            let mut f = file(&format!("a/{n}.flac"), title, n, Codec::Flac);
            f.tags.album = "Still Fools".into();
            f.tags.artists = vec![artist("Still Fools")];
            f.tags.album_artists = f.tags.artists.clone();
            f.duration = Some(DurationMs(201_000));
            add_file(&store, &f).await;
        }
        take(&store, &stream(1, OURS[0])).await;
        assert_eq!(count(&store, "SELECT COUNT(*) FROM track t JOIN copy c ON c.track_id = t.id").await, 9);
        let release = Id::from_raw(count(&store, "SELECT id FROM release").await);
        (store, dir, release)
    }

    /// As it stood before new streams were kept off: the other album's on ours.
    async fn mixed() -> (Store, tempfile::TempDir, Id<Release>) {
        let (store, dir, release) = owned().await;
        for (n, title) in (1..).zip(THEIRS) {
            take(&store, &stream(n + 20, title)).await;
        }
        let mut tx = store.write().await.unwrap();
        sqlx::query("UPDATE track SET position = position - 20, number = position - 20 WHERE position > 20")
            .execute(tx.conn())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        (store, dir, release)
    }

    async fn part(store: &Store, release: Id<Release>, album: Option<(&str, &[&str])>) -> u32 {
        let mut tx = store.write().await.unwrap();
        let left = tx.part_album(release, album).await.unwrap();
        tx.commit().await.unwrap();
        left
    }

    #[tokio::test]
    async fn streams_of_another_album_of_the_name_leave_ours() {
        let (store, _dir, release) = mixed().await;
        let found = store.mixed_albums().await.unwrap().remove(0);
        assert_eq!((found.release, found.title.as_str(), found.provider.as_str()), (release, "Still Fools", "ytmusic"));
        // Our own album's listing says nothing of them; the next one does.
        assert_eq!(part(&store, release, Some(("ytmusic:ours", &OURS))).await, 0);
        assert_eq!(store.mixed_albums().await.unwrap()[0].asked, ["ytmusic:ours"]);
        assert_eq!(part(&store, release, Some(("ytmusic:theirs", &THEIRS))).await, 5);
        identify(&store).await;
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 8);
        let other = Id::from_raw(count(&store, "SELECT MAX(id) FROM release").await);
        let theirs: Vec<_> = store.album_tracks(other).await.unwrap();
        let theirs: Vec<_> = theirs.iter().map(|t| (t.number, t.title.as_str())).collect();
        assert_eq!(theirs, (1..).map(Some).zip(THEIRS).collect::<Vec<_>>());
        assert_eq!(count(&store, "SELECT COUNT(DISTINCT release_group_id) FROM release").await, 2, "no edition of it");
        assert_eq!(store.mixed_albums().await.unwrap(), []);

        let event = count(&store, "SELECT MAX(id) FROM event WHERE kind = 'set_override'").await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 13);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 1);
        assert_eq!(store.mixed_albums().await.unwrap(), [], "not done again");
    }

    /// No search finds the other album (any more): its songs stand where ours do, and that is enough.
    #[tokio::test]
    async fn streams_at_the_places_of_our_songs_leave_without_a_listing() {
        let (store, _dir, release) = mixed().await;
        assert_eq!(part(&store, release, None).await, 5);
        identify(&store).await;
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 8);
        assert_eq!(count(&store, "SELECT COUNT(DISTINCT release_group_id) FROM release").await, 2, "no edition of it");
        assert_eq!(store.mixed_albums().await.unwrap(), []);

        // An album whose own songs stream too has them from a fuller edition.
        let (store, _dir, release) = mixed().await;
        for (n, title) in (1..).zip(OURS) {
            take(&store, &stream(n, title)).await;
        }
        assert_eq!(part(&store, release, None).await, 0);
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 13);
    }

    #[tokio::test]
    async fn the_streams_of_a_fuller_edition_stay() {
        let (store, _dir, release) = mixed().await;
        let fuller: Vec<&str> = THEIRS.into_iter().chain(OURS).collect();
        assert_eq!(part(&store, release, Some(("ytmusic:fuller", &fuller))).await, 0);
        assert_eq!(store.mixed_albums().await.unwrap(), [], "asked once");
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 13);
    }

    #[tokio::test]
    async fn a_new_stream_of_the_other_album_never_comes_onto_ours() {
        let (store, _dir, release) = owned().await;
        take(&store, &stream(5, "Rivers")).await;
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 8);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 2);
    }

    #[tokio::test]
    async fn another_album_of_the_same_name_is_a_release_of_its_own() {
        const GROUPS: &str =
            "SELECT COUNT(DISTINCT r.release_group_id) FROM release r JOIN track t ON t.release_id = r.id";
        let (store, _dir, ours) = untrue().await;
        let first = take(&store, &listed(2, "Loner")).await;
        let other = album_of(&store, first).await;
        assert_ne!(other, ours);
        // Its next songs find it, also at a place nobody holds on ours.
        for (n, title) in [(1, "Kindred"), (3, "Ashtray Wasp")] {
            let m = take(&store, &listed(n, title)).await;
            assert_eq!(album_of(&store, m).await, other, "{title}");
        }
        assert_eq!(take(&store, &listed(2, "Loner")).await.track, first.track);
        // One that stood alone joins it too.
        let alone = take(&store, &crate::NewStream { album: None, ..listed(4, "Truant") }).await;
        assert_ne!(album_of(&store, alone).await, other);
        let now = take(&store, &listed(4, "Truant")).await;
        assert_eq!(album_of(&store, now).await, other);
        identify(&store).await;
        assert_eq!(count(&store, GROUPS).await, 2, "no edition of it");
        assert_eq!(store.album_tracks(ours).await.unwrap().len(), 2);
        assert_eq!(store.album_tracks(other).await.unwrap().len(), 4);
    }

    #[tokio::test]
    async fn a_fuller_edition_in_another_order_joins_the_owned_album() {
        let (store, _dir, ours) = untrue().await;
        save(&store, &["Untitled", "Shell of Light", "Archangel", "Near Dark"]).await;
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 1);
        assert_eq!(store.album_tracks(ours).await.unwrap().len(), 4);
    }

    /// A song looked for because our album lists it comes onto it, whoever holds its place and although
    /// there is another album of the name.
    #[tokio::test]
    async fn the_missing_songs_of_a_saved_album_come_onto_it() {
        let (store, _dir, ours) = untrue().await;
        let m = take(&store, &listed(2, "Loner")).await;
        assert_ne!(album_of(&store, m).await, ours);
        for m in save(&store, &["Archangel", "Raver", "Near Dark", "Etched Headplate", "Homeless"]).await {
            assert_eq!(album_of(&store, m).await, ours);
        }
        assert_eq!(store.album_tracks(ours).await.unwrap().len(), 5);
    }

    /// The list of an owned album called like its artist, as it is looked up for the songs without a number.
    async fn know_list(store: &Store, release: Id<Release>, songs: &[&str]) {
        let songs: Vec<ListedSong> = (1..)
            .zip(songs)
            .map(|(n, t)| ListedSong { number: Some(n), title: (*t).into(), ..ListedSong::default() })
            .collect();
        let mut tx = store.write().await.unwrap();
        tx.put_album_list(release, Some(("musicbrainz", "x", &songs))).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// A row of a search: it names the album and gives no number.
    fn found(n: u32, title: &str) -> crate::NewStream {
        crate::NewStream { place: crate::TrackPlace::default(), ..stream(n, title) }
    }

    #[tokio::test]
    async fn a_search_row_the_list_lacks_is_not_on_an_album_called_like_its_artist() {
        let (store, _dir, release) = owned().await;
        know_list(&store, release, &[&OURS[..], &["Bonus Song"]].concat()).await;
        let bonus = take(&store, &found(9, "Bonus Song")).await;
        assert_eq!(album_of(&store, bonus).await, release, "the list has it");
        let other = take(&store, &found(5, "Rivers")).await;
        assert_ne!(album_of(&store, other).await, release);
        let next = take(&store, &found(1, "Sweet Daisy")).await;
        assert_eq!(album_of(&store, next).await, album_of(&store, other).await, "its next song finds it");
        identify(&store).await;
        assert_eq!(count(&store, "SELECT COUNT(DISTINCT release_group_id) FROM release").await, 2, "no edition of it");
    }

    #[tokio::test]
    async fn another_name_says_which_album_it_is_although_the_list_lacks_the_song() {
        let (store, _dir, ours) = untrue().await;
        know_list(&store, ours, &["Archangel", "Near Dark"]).await;
        let bonus = crate::NewStream { place: crate::TrackPlace::default(), ..listed(3, "Hidden Song") };
        let m = take(&store, &bonus).await;
        assert_eq!(album_of(&store, m).await, ours);
        assert_eq!(store.mixed_albums().await.unwrap(), []);
    }

    /// Those mixed before the list was known are parted by the provider's listing, undoably.
    #[tokio::test]
    async fn streams_without_a_number_leave_an_album_called_like_its_artist() {
        let (store, _dir, release) = owned().await;
        for (n, title) in (1..).zip(THEIRS) {
            take(&store, &found(n, title)).await;
        }
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 13);
        assert_eq!(store.mixed_albums().await.unwrap(), [], "nothing tells yet");
        know_list(&store, release, &OURS).await;
        assert_eq!(store.mixed_albums().await.unwrap().remove(0).release, release);
        assert_eq!(part(&store, release, Some(("ytmusic:theirs", &THEIRS))).await, 5);
        identify(&store).await;
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 8);
        let event = count(&store, "SELECT MAX(id) FROM event WHERE kind = 'set_override'").await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.album_tracks(release).await.unwrap().len(), 13);
    }

    fn bought(folder: &str, n: u32, title: &str, year: i32) -> crate::NewLocalFile {
        let mut f = file(&format!("{folder}/{n}.flac"), title, n, Codec::Flac);
        f.tags.album = "The Lanterns".into();
        f.tags.artists = vec![artist("The Lanterns")];
        f.tags.album_artists = f.tags.artists.clone();
        f.tags.edition.date = chorus_domain::release::PartialDate::year_only(year);
        f
    }

    #[tokio::test]
    async fn the_files_of_a_second_album_called_like_its_artist_are_an_album() {
        let (store, _dir) = store().await;
        for (folder, year, songs) in
            [("one", 2016, ["Harbour", "Low Tide"]), ("two", 2024, ["Signal Fire", "Undertow"])]
        {
            for (n, title) in (1..).zip(songs) {
                add_file(&store, &bought(folder, n, title, year)).await;
            }
        }
        // Another scan finds each where it was.
        add_file(&store, &bought("two", 1, "Signal Fire", 2024)).await;
        identify(&store).await;
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 2);
        assert_eq!(count(&store, "SELECT COUNT(DISTINCT release_group_id) FROM release").await, 2);
        assert_eq!(count(&store, "SELECT MAX(n) FROM (SELECT COUNT(*) n FROM track GROUP BY release_id)").await, 2);
    }

    /// The second disc without a disc number, and a reissue's file: one album.
    #[tokio::test]
    async fn files_of_one_year_or_one_song_stay_together() {
        let (store, _dir) = store().await;
        add_file(&store, &bought("one/cd1", 1, "Harbour", 2016)).await;
        add_file(&store, &bought("one/cd2", 1, "Signal Fire", 2016)).await;
        add_file(&store, &bought("reissue", 1, "Harbour (Remastered)", 2020)).await;
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 1);
    }
}
