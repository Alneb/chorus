//! Songs found by a line of their lyrics (`lyrics_fts`, an FTS5 index the table's triggers keep).

use std::collections::HashSet;

use chorus_search::fold;

use crate::{Result, Store, TrackRow};

/// Versions read for a page of songs: one song has several, and some can't be played.
const READ: u32 = 60;
/// A single word is in too many songs to say anything.
const WORDS: usize = 2;

/// A song and the line of its lyrics that was meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsHit {
    pub track: TrackRow,
    pub line: String,
}

/// The words of a text, folded as the names are.
fn words(text: &str) -> Vec<String> {
    let apart = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    apart.map(fold).collect()
}

/// A line without the times that synced lyrics carry: `[00:12.30]` before it, `<00:12.30>` between its words.
fn sung(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut until = None;
    for c in line.chars() {
        match (until, c) {
            (Some(end), c) if c == end => until = None,
            (None, '[') => until = Some(']'),
            (None, '<') => until = Some('>'),
            (None, c) => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The line that has the most of these words; the first of several.
fn best_line(body: &str, asked: &[String]) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for line in body.lines().map(sung) {
        let has = words(&line);
        let n = asked.iter().filter(|w| has.iter().any(|h| h.starts_with(w.as_str()))).count();
        if n > best.as_ref().map_or(0, |(most, _)| *most) {
            best = Some((n, line));
        }
    }
    best.map(|(_, line)| line)
}

impl Store {
    /// Songs whose lyrics have these words, those that have them in this order first. The last word may be unfinished.
    /// Nothing for a single word. Only songs that can be played, each once.
    pub async fn tracks_by_lyrics(&self, query: &str, most: usize) -> Result<Vec<LyricsHit>> {
        let apart: Vec<&str> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        if apart.len() < WORDS {
            return Ok(Vec::new());
        }
        let asked = words(query);
        let in_order = format!("\"{}\"*", apart.join(" "));
        let anywhere = format!("\"{}\"*", apart.join("\" \""));
        let mut seen = HashSet::new();
        let mut found: Vec<(i64, String)> = Vec::new();
        for how in [in_order, anywhere] {
            if found.len() >= most {
                break;
            }
            let rows: Vec<(i64, i64, String)> = sqlx::query_as(
                "SELECT x.recording, x.track, x.body FROM (
                   SELECT l.recording_id AS recording, l.body AS body, f.rank AS place,
                          (SELECT t.id FROM track t JOIN release r ON r.id = t.release_id
                            WHERE t.recording_id = l.recording_id AND r.hidden = 0
                              AND EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1)
                            ORDER BY t.id LIMIT 1) AS track
                     FROM lyrics_fts f JOIN lyrics l ON l.id = f.rowid
                     JOIN recording rec ON rec.id = l.recording_id AND rec.hidden = 0
                    WHERE lyrics_fts MATCH ? ORDER BY f.rank LIMIT ?) x
                  WHERE x.track IS NOT NULL ORDER BY x.place",
            )
            .bind(how)
            .bind(READ)
            .fetch_all(self.reader())
            .await?;
            for (recording, track, body) in rows {
                if found.len() < most && seen.insert(recording) {
                    found.extend(best_line(&body, &asked).map(|line| (track, line)));
                }
            }
        }
        let ids: Vec<i64> = found.iter().map(|(id, _)| *id).collect();
        let mut rows = self.track_rows(&ids).await?;
        let hits = found.into_iter().filter_map(|(id, line)| {
            let at = rows.iter().position(|r| r.id.raw() == id)?;
            Some(LyricsHit { track: rows.swap_remove(at), line })
        });
        Ok(hits.collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, store_with_lib};

    #[test]
    fn the_line_that_was_meant_is_told_without_its_times() {
        let body =
            "[ti:Creep]\n[00:12.30]But I'm a <00:13.10>creep\n[00:15.00]I'm a weirdo\nWhat the hell am I doing here";
        assert_eq!(best_line(body, &words("im a weirdo")).as_deref(), Some("I'm a weirdo"));
        assert_eq!(best_line(body, &words("but i'm a cre")).as_deref(), Some("But I'm a creep"));
        assert_eq!(best_line(body, &words("zebra")), None);
    }

    #[tokio::test]
    async fn a_song_is_found_by_a_line_of_it() {
        let (store, _dir) = store_with_lib().await;
        let songs = [
            ("One", "[00:01.00]Déjame dormir\n[00:04.00]que mañana hay que madrugar"),
            ("Two", "mañana no quiero dormir\ndéjame en paz"),
        ];
        for (n, (title, body)) in (1u32..).zip(songs) {
            let (song, _) = add_file(&store, &file(&format!("a/0{n}.opus"), title, n, Codec::Opus)).await;
            let mut tx = store.write().await.unwrap();
            let format = if body.starts_with('[') { ("line", "lrc") } else { ("none", "plain") };
            sqlx::query(
                "INSERT INTO lyrics (uuid, recording_id, kind, sync, format, body, source, fetched_at)
                 VALUES (?, ?, 'original', ?, ?, ?, 'lrclib', 1)",
            )
            .bind(format!("{n:08}-1111-4111-8111-111111111111"))
            .bind(song.raw())
            .bind(format.0)
            .bind(format.1)
            .bind(body)
            .execute(tx.conn())
            .await
            .unwrap();
            tx.commit().await.unwrap();
        }
        let found = async |q: &str| -> Vec<(String, String)> {
            let hits = store.tracks_by_lyrics(q, 10).await.unwrap();
            hits.into_iter().map(|h| (h.track.title, h.line)).collect()
        };
        let one = ("One".to_owned(), "Déjame dormir".to_owned());
        assert_eq!(found("dejame dorm").await[0], one, "in this order first, without accents, unfinished");
        assert_eq!(found("dejame dorm").await.len(), 2, "then those that have both words somewhere");
        assert_eq!(found("hay que madrugar").await, [("One".into(), "que mañana hay que madrugar".into())]);
        assert_eq!(found("dormir").await, [], "a single word says nothing");
        assert_eq!(found("\" OR *").await, []);

        let mut tx = store.write().await.unwrap();
        sqlx::query("DELETE FROM lyrics").execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(found("dejame dormir").await, [], "lyrics that are gone find nothing");
    }
}
