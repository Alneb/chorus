//! The pairs of an identify pass: judged within their buckets, joined into groups, and kept apart where
//! somebody or something says so.

use std::collections::{HashMap, HashSet};

use chorus_metadata::rules::{Evidence, Verdict};

/// A bucket larger than this is not judged pair by pair (a title like "Intro" by one artist
/// across 300 albums); its pairs would be noise. Logged by the caller through the report.
pub(crate) const MAX_BUCKET: usize = 64;

/// One candidate: its row id and uuid, plus the facts the rules read.
pub(crate) struct Candidate<F> {
    pub(crate) id: i64,
    pub(crate) uuid: String,
    pub(crate) facts: F,
}

/// A judged pair, by index into the candidate list.
pub(crate) struct Judged {
    pub(crate) a: usize,
    pub(crate) b: usize,
    pub(crate) verdict: Verdict,
    pub(crate) evidence: Vec<Evidence>,
}

/// What judging the buckets came to.
#[derive(Default)]
pub(crate) struct Judging {
    /// The pairs that are, or may be, one.
    pub(crate) worth: Vec<Judged>,
    /// Every pair judged, whatever came of it.
    pub(crate) seen: HashSet<(usize, usize)>,
    /// The buckets too large to judge.
    pub(crate) skipped: Vec<HashSet<usize>>,
}

impl Judging {
    /// Whether this pair (uuids; `index` holds the candidates still there) belonged together in a
    /// bucket but was never judged.
    pub(crate) fn left_out(&self, index: &HashMap<&str, usize>, pair: &[String]) -> bool {
        let [a, b] = pair else { return false };
        let (Some(&a), Some(&b)) = (index.get(a.as_str()), index.get(b.as_str())) else { return false };
        !self.seen.contains(&(a.min(b), a.max(b))) && self.skipped.iter().any(|s| s.contains(&a) && s.contains(&b))
    }
}

/// The pair's subjects as stored in `review_item` and `match_label`: sorted uuids.
pub(crate) fn subjects(a: &str, b: &str) -> String {
    let mut v = [a, b];
    v.sort_unstable();
    serde_json::to_string(&v).unwrap_or_default()
}

/// Union-find over candidate indexes.
pub(crate) struct Components(Vec<usize>);

impl Components {
    pub(crate) fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    pub(crate) fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    /// The indexes by what they are joined to, each group in order.
    pub(crate) fn groups(&mut self) -> Vec<Vec<usize>> {
        let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in 0..self.0.len() {
            members.entry(self.root(i)).or_default().push(i);
        }
        members.into_values().collect()
    }

    pub(crate) fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.root(a), self.root(b));
        if ra != rb {
            self.0[ra.max(rb)] = ra.min(rb);
        }
    }
}

/// What becomes of a connected group: each survivor (`first` of those left) with those that go into it. A
/// member goes in by a pair judged one with somebody who is in already, never by way of one that stays out,
/// and never beside one it stands apart from. Those left over join among themselves.
pub(crate) fn joining(
    group: Vec<usize>,
    one: &HashSet<(usize, usize)>,
    first: impl Fn(&[usize]) -> Option<usize>,
    apart: impl Fn(usize, usize) -> bool,
) -> Vec<(usize, Vec<usize>)> {
    let (mut left, mut out) = (group, Vec::new());
    while left.len() > 1 {
        let Some(survivor) = first(&left) else { break };
        let mut joined = vec![survivor];
        left.retain(|m| *m != survivor);
        let goes_in = |joined: &[usize], m: usize| {
            joined.iter().any(|&j| one.contains(&(m.min(j), m.max(j)))) && !joined.iter().any(|&j| apart(m, j))
        };
        while let Some(at) = left.iter().position(|&m| goes_in(&joined, m)) {
            joined.push(left.remove(at));
        }
        if joined.len() > 1 {
            out.push((survivor, joined.split_off(1)));
        }
    }
    out
}

/// The questions to ask now, of `n` candidates: the surest first, and none between two that others join
/// already. Three alike are two questions: "yes" to both settles the third, and after a "no" it is asked.
pub(crate) fn to_ask(mut reviews: Vec<(&Judged, f64)>, n: usize) -> Vec<(&Judged, f64)> {
    reviews.sort_by(|(x, sure), (y, other)| other.total_cmp(sure).then((x.a, x.b).cmp(&(y.a, y.b))));
    let mut asked = Components::new(n);
    reviews.retain(|(j, _)| {
        let new = asked.root(j.a) != asked.root(j.b);
        asked.join(j.a, j.b);
        new
    });
    reviews
}

/// The judged pairs nobody refused.
pub(crate) struct Links<'a> {
    /// What the merges join.
    pub(crate) comps: Components,
    /// Why each of those goes with another.
    pub(crate) why: HashMap<usize, (Vec<Evidence>, f64)>,
    /// The pairs judged one.
    pub(crate) one: HashSet<(usize, usize)>,
    /// The pairs to ask about.
    pub(crate) reviews: Vec<(&'a Judged, f64)>,
}

pub(crate) fn links<'a, F>(cands: &[Candidate<F>], worth: &'a [Judged], refused: &HashSet<String>) -> Links<'a> {
    let (comps, why) = (Components::new(cands.len()), HashMap::new());
    let mut links = Links { comps, why, one: HashSet::new(), reviews: Vec::new() };
    for j in worth.iter().filter(|j| !refused.contains(&subjects(&cands[j.a].uuid, &cands[j.b].uuid))) {
        match j.verdict {
            Verdict::Merge { confidence } => {
                links.comps.join(j.a, j.b);
                links.one.insert((j.a, j.b));
                for i in [j.a, j.b] {
                    links.why.entry(i).or_insert_with(|| (j.evidence.clone(), confidence));
                }
            }
            Verdict::Review { confidence } => links.reviews.push((j, confidence)),
            Verdict::Distinct => {}
        }
    }
    links
}

/// Judge every pair of every bucket once.
pub(crate) fn judge_buckets<F>(
    cands: &[Candidate<F>],
    buckets: impl IntoIterator<Item = Vec<usize>>,
    judge: impl Fn(&F, &F) -> (Verdict, Vec<Evidence>),
) -> Judging {
    let mut out = Judging::default();
    for bucket in buckets {
        if bucket.len() < 2 {
            continue;
        }
        if bucket.len() > MAX_BUCKET {
            out.skipped.push(bucket.into_iter().collect());
            continue;
        }
        for (i, &a) in bucket.iter().enumerate() {
            for &b in &bucket[i + 1..] {
                let pair = (a.min(b), a.max(b));
                if !out.seen.insert(pair) {
                    continue;
                }
                let (verdict, evidence) = judge(&cands[pair.0].facts, &cands[pair.1].facts);
                if verdict != Verdict::Distinct {
                    out.worth.push(Judged { a: pair.0, b: pair.1, verdict, evidence });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of a chain 0-3-1-2 where 0 and 1 stand apart, 2 is only like 1: it goes with 1, not with 0.
    #[test]
    fn nobody_joins_by_way_of_one_that_stays_out() {
        let one = HashSet::from([(0, 3), (1, 3), (1, 2)]);
        let apart = |a: usize, b: usize| (a.min(b), a.max(b)) == (0, 1);
        let joins = joining(vec![0, 1, 2, 3], &one, |left| left.first().copied(), apart);
        assert_eq!(joins, [(0, vec![3]), (1, vec![2])]);
        let all = joining(vec![0, 1, 2, 3], &one, |left| left.first().copied(), |_, _| false);
        assert_eq!(all, [(0, vec![3, 1, 2])], "nothing in the way");
    }

    #[test]
    fn three_alike_are_two_questions() {
        let pair = |a, b| Judged { a, b, verdict: Verdict::Review { confidence: 0.5 }, evidence: Vec::new() };
        let (ab, ac, bc, de) = (pair(0, 1), pair(0, 2), pair(1, 2), pair(3, 4));
        let asked = |reviews: Vec<(&Judged, f64)>| -> Vec<(usize, usize)> {
            to_ask(reviews, 5).into_iter().map(|(j, _)| (j.a, j.b)).collect()
        };
        assert_eq!(asked(vec![(&de, 0.5), (&bc, 0.5), (&ac, 0.5), (&ab, 0.5)]), [(0, 1), (0, 2), (3, 4)]);
        assert_eq!(asked(vec![(&ab, 0.5), (&ac, 0.5), (&bc, 0.6)]), [(1, 2), (0, 1)], "the surest first");
        assert_eq!(asked(vec![(&bc, 0.5), (&ac, 0.5)]), [(0, 2), (1, 2)], "after a no to the first");
    }
}
