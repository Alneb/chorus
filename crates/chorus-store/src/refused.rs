//! What was said not to be one, for every pass that merges.

use std::collections::{HashMap, HashSet};

use crate::identify::subjects;
use crate::{Result, WriteTx};

impl WriteTx {
    /// Pairs never to merge again: undone merges and rejected reviews, also by the ids their sides
    /// were merged into since.
    pub(crate) async fn refused_pairs(&mut self) -> Result<HashSet<String>> {
        let rows = sqlx::query_scalar!(
            r#"SELECT subjects AS "s!: String" FROM match_label WHERE label = 0
               UNION SELECT subjects FROM review_item WHERE state = 'rejected'"#
        )
        .fetch_all(self.conn())
        .await?;
        // Labels of other things than pairs of rows have another shape.
        let pairs: Vec<[String; 2]> = rows.iter().filter_map(|s| serde_json::from_str(s).ok()).collect();
        let sides: Vec<&str> = pairs.iter().flatten().map(String::as_str).collect();
        let sides = serde_json::to_string(&sides).unwrap_or_default();
        // Unchecked: sqlx can't describe `json_each`. One hop reaches the survivor (`uid.rs`).
        let since: HashMap<String, String> = sqlx::query_as(
            "SELECT d.old_uuid, coalesce(s.uuid, g.uuid, r.uuid, a.uuid) FROM redirect d
               LEFT JOIN recording s ON d.entity = 'recording' AND s.id = d.new_id
               LEFT JOIN release_group g ON d.entity = 'release_group' AND g.id = d.new_id
               LEFT JOIN release r ON d.entity = 'release' AND r.id = d.new_id
               LEFT JOIN artist a ON d.entity = 'artist' AND a.id = d.new_id
             WHERE d.old_uuid IN (SELECT value FROM json_each(?)) AND coalesce(s.uuid, g.uuid, r.uuid, a.uuid) IS NOT NULL",
        )
        .bind(sides)
        .fetch_all(self.conn())
        .await?
        .into_iter()
        .collect();
        let now = |side: &String| since.get(side).unwrap_or(side).clone();
        let moved: Vec<String> = pairs
            .iter()
            .filter(|pair| pair.iter().any(|side| since.contains_key(side)))
            .map(|[a, b]| (now(a), now(b)))
            .filter(|(a, b)| a != b)
            .map(|(a, b)| subjects(&a, &b))
            .collect();
        Ok(rows.into_iter().chain(moved).collect())
    }
}
