//! What a person says about a song's words (`lyrics_say`, LYRICS.md §6): the lines come sooner or
//! later, and one version stands first.

use chorus_domain::change::Change;
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, UserId};
use chorus_domain::lyrics::{Language, LyricsKind, LyricsSource};
use serde_json::{Map, Value, json};

use crate::lyrics::StoredLyrics;
use crate::merge::Step;
use crate::{Result, Store, StoreError, WriteTx};

/// The furthest the lines can be moved, either way.
pub const MOST_MOVED_MS: i64 = 60_000;

/// One person's word on the versions in one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsSay {
    source: String,
    kind: String,
    language: String,
    /// Positive: the lines come sooner.
    pub offset_ms: i64,
    /// Shown before every other version.
    pub chosen: bool,
}

fn place(source: LyricsSource, kind: LyricsKind, language: Option<&Language>) -> (&'static str, &'static str, &str) {
    (source.as_str(), kind.as_str(), language.map_or("", Language::as_str))
}

impl LyricsSay {
    /// Whether it is about `version`.
    pub fn is_of(&self, version: &StoredLyrics) -> bool {
        place(version.source, version.kind, version.language.as_ref()) == (&*self.source, &*self.kind, &*self.language)
    }
}

impl Store {
    /// What `user` said about a recording's versions.
    pub async fn lyrics_says(&self, user: UserId, recording: Id<Recording>) -> Result<Vec<LyricsSay>> {
        let (u, r) = (user.raw(), recording.raw());
        Ok(sqlx::query_as!(
            LyricsSay,
            r#"SELECT source, kind, language, offset_ms, chosen AS "chosen!: bool" FROM lyrics_say
               WHERE user_id = ? AND recording_id = ? ORDER BY source, kind, language"#,
            u,
            r
        )
        .fetch_all(self.reader())
        .await?)
    }
}

impl WriteTx {
    /// Move the lines of `version` for `user`, and show it first (`chosen`) or where it belongs.
    /// Neither: nothing is kept.
    pub async fn say_lyrics(
        &mut self,
        user: UserId,
        recording: Id<Recording>,
        version: &StoredLyrics,
        offset_ms: i64,
        chosen: bool,
    ) -> Result<()> {
        if offset_ms.abs() > MOST_MOVED_MS {
            return Err(StoreError::Refused("the lines can be moved by a minute at most".into()));
        }
        let (u, r) = (user.raw(), recording.raw());
        let (source, kind, language) = place(version.source, version.kind, version.language.as_ref());
        sqlx::query!(
            "DELETE FROM lyrics_say WHERE user_id = ? AND recording_id = ? AND source = ? AND kind = ? AND language = ?",
            u,
            r,
            source,
            kind,
            language
        )
        .execute(self.conn())
        .await?;
        if chosen {
            self.choose_no_lyrics(user, recording).await?;
        }
        if chosen || offset_ms != 0 {
            sqlx::query!(
                "INSERT INTO lyrics_say (user_id, recording_id, source, kind, language, offset_ms, chosen)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
                u,
                r,
                source,
                kind,
                language,
                offset_ms,
                chosen
            )
            .execute(self.conn())
            .await?;
        }
        self.record(Change::Assets { recording });
        Ok(())
    }

    /// The version `user` chose before goes back to its place; what only said that says nothing now.
    pub(crate) async fn choose_no_lyrics(&mut self, user: UserId, recording: Id<Recording>) -> Result<()> {
        let (u, r) = (user.raw(), recording.raw());
        sqlx::query!(
            "DELETE FROM lyrics_say WHERE user_id = ? AND recording_id = ? AND chosen = 1 AND offset_ms = 0",
            u,
            r
        )
        .execute(self.conn())
        .await?;
        sqlx::query!("UPDATE lyrics_say SET chosen = 0 WHERE user_id = ? AND recording_id = ? AND chosen = 1", u, r)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Before `from` is merged into `into`: where a person chose a version for both, the survivor's stands
    /// first, and the other keeps how far its lines were moved.
    pub(crate) async fn choose_one_lyrics(&mut self, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let both: Vec<(i64, String, String, String)> = sqlx::query_as(
            "UPDATE lyrics_say SET chosen = 0 WHERE recording_id = ?1 AND chosen = 1 AND offset_ms <> 0
               AND user_id IN (SELECT user_id FROM lyrics_say WHERE recording_id = ?2 AND chosen = 1)
             RETURNING user_id, source, kind, language",
        )
        .bind(from)
        .bind(into)
        .fetch_all(self.conn())
        .await?;
        for (user, source, kind, language) in both {
            let key = [
                ("user_id", json!(user)),
                ("recording_id", json!(from)),
                ("source", json!(source)),
                ("kind", json!(kind)),
                ("language", json!(language)),
            ];
            let row = |columns: &[(&str, Value)]| -> Map<String, Value> {
                columns.iter().map(|(c, v)| ((*c).to_owned(), v.clone())).collect()
            };
            steps.push(Step::Updated {
                table: "lyrics_say".into(),
                key: row(&key),
                before: row(&[("chosen", json!(1))]),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::merge::tests::dump;
    use crate::merge::{Actor, Decision, MergeKind};
    use crate::testutil::{add_file, file, store};

    #[tokio::test]
    async fn moved_lines_stay_moved_when_two_songs_become_one() {
        let (store, _dir) = store().await;
        let (a, _) = add_file(&store, &file("a/1.opus", "Archangel", 1, Codec::Opus)).await;
        let (b, _) = add_file(&store, &file("b/2.opus", "Near Dark", 2, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        for (song, source, offset) in [(a, "file", 0), (b, "lrclib", 700)] {
            sqlx::query("INSERT INTO lyrics_say VALUES (?, ?, ?, 'original', '', ?, 1)")
                .bind(me.raw())
                .bind(song.raw())
                .bind(source)
                .bind(offset)
                .execute(tx.conn())
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
        let before = dump(&store).await;
        let mut tx = store.write().await.unwrap();
        let why = Decision::by_hand(&Actor::Auto);
        let event = tx.merge(MergeKind::Recording, b.raw(), a.raw(), &why).await.unwrap();
        tx.commit().await.unwrap();
        let says = store.lyrics_says(me, a).await.unwrap();
        let says: Vec<_> = says.iter().map(|s| (s.source.as_str(), s.offset_ms, s.chosen)).collect();
        assert_eq!(says, [("file", 0, true), ("lrclib", 700, false)]);
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(dump(&store).await, before);
    }
}
