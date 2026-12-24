//! Finding a user's listens by words: "when did I hear that?".

use chorus_domain::id::UserId;
use chorus_domain::matching::fold;
use chorus_domain::time::UnixMs;

use crate::scrobble::StoredListen;
use crate::{Result, Store};

/// The words of a search, as they are compared: without case, accents or punctuation; what has nothing
/// but punctuation ("!!!") as it is written.
fn folded(text: &str) -> String {
    let plain = fold(text);
    if plain.is_empty() { text.trim().to_lowercase() } else { plain }
}

/// What is looked for: words anywhere, and what was typed in quotes, which stands so in one of the names.
struct Sought {
    words: Vec<String>,
    whole: Vec<String>,
}

impl Sought {
    fn of(typed: &str) -> Self {
        let (mut words, mut whole) = (Vec::new(), Vec::new());
        // Every other part is inside quotes; a quote nobody closed is only a word's.
        let parts: Vec<&str> = typed.split('"').collect();
        let closed = parts.len() % 2 == 1;
        for (i, part) in parts.iter().enumerate().filter(|(_, p)| !p.trim().is_empty()) {
            if i % 2 == 1 && (closed || i + 1 < parts.len()) {
                whole.push(format!(" {} ", folded(part)));
            } else {
                words.extend(folded(part).split_whitespace().map(str::to_owned));
            }
        }
        Self { words, whole }
    }

    fn are_in(&self, names: [&str; 3]) -> bool {
        let names = names.map(|n| format!(" {} ", folded(n)));
        self.words.iter().all(|w| names.iter().any(|n| n.contains(w.as_str())))
            && self.whole.iter().all(|w| names.iter().any(|n| n.contains(w.as_str())))
    }
}

impl Store {
    /// The user's listens whose title, artist or album has every one of `words`, the newest first, before
    /// `before`; words in quotes stand together. Each text is compared once, however often it was played: its key is a hash, and SQLite
    /// knows no accents.
    pub async fn listens_found(
        &self,
        user: UserId,
        words: &str,
        before: Option<UnixMs>,
        count: u32,
    ) -> Result<Vec<StoredListen>> {
        let sought = Sought::of(words);
        let (user, before, count) = (user.raw(), before.map_or(i64::MAX, |b| b.0), i64::from(count));
        let texts = sqlx::query!(
            r#"SELECT messy_key AS "key!: String", artist AS "artist!: String", title AS "title!: String",
                      release AS "album?: String"
               FROM listen WHERE user_id = ? GROUP BY messy_key"#,
            user
        )
        .fetch_all(self.reader())
        .await?;
        let keys: Vec<String> = texts
            .into_iter()
            .filter(|t| sought.are_in([&t.title, &t.artist, t.album.as_deref().unwrap_or_default()]))
            .map(|t| t.key)
            .collect();
        let keys = serde_json::Value::from(keys).to_string();
        let ids = sqlx::query_scalar!(
            r#"SELECT l.id AS "id!: i64" FROM json_each(?1) j CROSS JOIN listen l ON l.user_id = ?2 AND l.messy_key = j.value
               WHERE l.listened_at < ?3 ORDER BY l.listened_at DESC, l.id DESC LIMIT ?4"#,
            keys,
            user,
            before,
            count
        )
        .fetch_all(self.reader())
        .await?;
        self.listen_rows(&ids).await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};

    use super::*;
    use crate::testutil::{scrobbler, store};

    #[tokio::test]
    async fn listens_are_found_by_words_the_newest_first() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let (user, client) = scrobbler(&mut tx).await;
        let heard = [
            (1_000_000, "Zucchero", "Baila (Sexy Thing)", Some("Shake")),
            (2_000_000, "Alcalá Norte", "La vida cañón", None),
            (3_000_000, "ZUCCHERO", "Baila (sexy thing)", Some("Shake")),
            (4_000_000, "!!!", "Must Be the Moon", None),
            (5_000_000, "Folkstone Lamps", "Bella mare", Some("Clandestine harbour")),
            (6_000_000, "M-Clan", "Carolina", None),
        ];
        for (at, artist, title, album) in heard {
            let text = ListenText::new(artist, title, album).unwrap();
            let l =
                NewListen { user, at: UnixMs(at), text, origin: ListenOrigin::External { client }, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();
        let found = async |words: &str, before: Option<i64>, count| -> Vec<i64> {
            let all = store.listens_found(user, words, before.map(UnixMs), count).await.unwrap();
            all.into_iter().map(|l| l.at.0).collect()
        };
        assert_eq!(found("baila zucch", None, 9).await, [3_000_000, 1_000_000], "words of both names, however written");
        assert_eq!(found("shake", Some(3_000_000), 9).await, [1_000_000], "the album too; the next page");
        assert_eq!(found("SHAKE", None, 1).await, [3_000_000]);
        assert_eq!(found("canon alcala", None, 9).await, [2_000_000], "without accents");
        assert_eq!(found("!!!", None, 9).await, [4_000_000]);
        assert_eq!(found("m-clan", None, 9).await, [6_000_000, 5_000_000], "words are found inside others");
        assert_eq!(found("\"M-Clan\"", None, 9).await, [6_000_000], "in quotes they stand together, whole");
        assert_eq!(found("\"m-clan\" caro", None, 9).await, [6_000_000]);
        assert_eq!(found("\"must be", None, 9).await, [4_000_000], "a quote left open says nothing");
        assert_eq!(found("baila norte", None, 9).await, [0; 0], "every word");
    }
}
