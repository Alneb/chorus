//! Search without the server (MIRROR.md §As built): the mirror's full-text index, and when nothing
//! has the words as typed, the words they were probably meant to be [G-027].

use chorus_domain::matching::{fold, typed_for};
use sqlx::Row;

use super::{DocKey, Mirror, Result};

/// The most words one mistyped word is taken for.
const NEAR_WORDS: usize = 8;

impl Mirror {
    /// Offline search over mirrored albums, recordings and artists (titles, credited names,
    /// aliases; accents and case ignored, every word a prefix), best first. When that finds nothing,
    /// words a letter or two away count too. Its ranking is its own, not the server's (MIRROR.md,
    /// question 3): exempt from the parity test.
    pub async fn search(&self, query: &str, limit: u32) -> Result<Vec<DocKey>> {
        let words = words(query);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let as_typed: Vec<String> = words.iter().map(|w| prefix(w)).collect();
        let found = self.matching(&as_typed.join(" "), limit).await?;
        if !found.is_empty() {
            return Ok(found);
        }
        let known: Vec<String> = sqlx::query_scalar("SELECT term FROM doc_search_words").fetch_all(&self.pool).await?;
        let meant: Vec<String> = words.iter().map(|w| meant(w, &known)).collect();
        if meant == as_typed { Ok(Vec::new()) } else { self.matching(&meant.join(" AND "), limit).await }
    }

    async fn matching(&self, fts: &str, limit: u32) -> Result<Vec<DocKey>> {
        // bm25 weights: the title counts five times the names.
        let rows = sqlx::query(
            "SELECT kind, id FROM doc_search WHERE doc_search MATCH ? ORDER BY bm25(doc_search, 0, 0, 5, 1) LIMIT ?",
        )
        .bind(fts)
        .bind(i64::from(limit.clamp(1, 200)))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(|r| DocKey::parse(&r.try_get::<String, _>(0)?, &r.try_get::<String, _>(1)?)).collect()
    }
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect()
}

/// One word for FTS5: quoted (so `-`, `:` or `"` mean nothing), and the start of a word is enough.
fn prefix(word: &str) -> String {
    format!("\"{word}\"*")
}

/// The word as typed, or one of the nearest known ones.
fn meant(word: &str, known: &[String]) -> String {
    let folded = fold(word);
    let mut near: Vec<(usize, &str)> =
        known.iter().filter_map(|k| Some((typed_for(&folded, k)?, k.as_str()))).collect();
    if near.is_empty() {
        return prefix(word);
    }
    near.sort_unstable();
    let near = near.iter().take(NEAR_WORDS).map(|(_, k)| format!("\"{k}\""));
    format!("({})", std::iter::once(prefix(word)).chain(near).collect::<Vec<_>>().join(" OR "))
}
