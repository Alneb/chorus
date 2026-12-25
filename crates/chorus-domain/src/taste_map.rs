//! One's music as a map (docs/design/TASTE-MAP.md): where each artist stands, and which belong together. Pure.

use std::collections::BTreeMap;

/// Ties each artist keeps, the strongest.
const TIES: usize = 8;
const ROUNDS: u32 = 300;
/// Half the side of the square they begin in.
const BEGIN: f64 = 10.0;
/// Free room between two circles.
const GAP: f64 = 0.35;
/// Rounds of asking which group each belongs to; it settles sooner.
const ASKED: usize = 30;

/// An artist on the map. Its radius is in the map's own units, as `x` and `y` are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    /// The area it belongs to: its number is that of one of its artists.
    pub area: usize,
}

/// Who an artist is near to: by its place in the list, or somebody outside it, and how near (0 to 1).
pub type Near = (u64, f64);

/// Lay out artists. `plays`: how often each was played. `near`: for each, whom the map of music puts near it, by any
/// number that is the same for the same artist; `me`: the number of each. `before`: where they stood last time.
pub fn lay_out(plays: &[u32], me: &[u64], near: &[Vec<Near>], before: &[Option<(f64, f64)>]) -> Vec<Spot> {
    let n = plays.len().min(me.len()).min(near.len());
    let ties = ties(&me[..n], &near[..n]);
    let most = f64::from(plays.iter().take(n).copied().max().unwrap_or(1).max(1));
    let radius: Vec<f64> = plays.iter().take(n).map(|p| 1.1_f64.mul_add((f64::from(*p) / most).sqrt(), 0.25)).collect();
    let mut at = begin(&ties, before);
    let calm = before.iter().take(n).any(Option::is_some);
    for round in 0..ROUNDS {
        let cool = 1.0 - f64::from(round) / f64::from(ROUNDS);
        // A map that was there moves little.
        step(&mut at, &ties, if calm { 0.25 * cool } else { cool });
        if round * 10 > ROUNDS * 6 {
            apart(&mut at, &radius);
        }
    }
    // Whoever is left on another is put beside it: a crowd takes more rounds than the others.
    for _ in 0..200 {
        if !apart(&mut at, &radius) {
            break;
        }
    }
    let areas = areas(&ties);
    at.iter().zip(radius).zip(areas).map(|(((x, y), radius), area)| Spot { x: *x, y: *y, radius, area }).collect()
}

/// The free place nearest to `at` for one more circle, among those there (`x`, `y`, radius).
pub fn beside(there: &[(f64, f64, f64)], at: (f64, f64), radius: f64) -> (f64, f64) {
    let free = |x: f64, y: f64| there.iter().all(|(a, b, r)| (x - a).hypot(y - b) >= r + radius + GAP);
    // Along a spiral whose steps are about as long as its arms are apart.
    let mut turn = 0.0_f64;
    for _ in 0..20_000 {
        let out = 0.05 * turn;
        let (x, y) = (out.mul_add(turn.cos(), at.0), out.mul_add(turn.sin(), at.1));
        if free(x, y) {
            return (x, y);
        }
        turn += 0.3 / out.max(0.3);
    }
    at
}

/// Each artist's ties, by both ways, 0 to 1.
fn ties(me: &[u64], near: &[Vec<Near>]) -> Vec<BTreeMap<usize, f64>> {
    let place: BTreeMap<u64, usize> = me.iter().enumerate().map(|(i, m)| (*m, i)).collect();
    // What each is made of: itself, and whom it is near to.
    let made: Vec<BTreeMap<u64, f64>> = near
        .iter()
        .zip(me)
        .map(|(list, m)| list.iter().map(|(o, s)| (*o, s.clamp(0.0, 1.0))).chain([(*m, 1.0)]).collect())
        .collect();
    let long: Vec<f64> = made.iter().map(|m| m.values().map(|s| s * s).sum::<f64>().sqrt()).collect();
    let mut holds: BTreeMap<u64, Vec<(usize, f64)>> = BTreeMap::new();
    for (i, m) in made.iter().enumerate() {
        for (o, s) in m {
            holds.entry(*o).or_default().push((i, *s));
        }
    }
    let strongest = |i: usize| -> Vec<(usize, f64)> {
        let mut to: BTreeMap<usize, f64> = BTreeMap::new();
        for (o, s) in &made[i] {
            for (j, t) in holds.get(o).into_iter().flatten().filter(|(j, _)| *j != i) {
                *to.entry(*j).or_default() += s * t / (long[i] * long[*j]);
            }
        }
        for (o, s) in &near[i] {
            if let Some(j) = place.get(o).filter(|j| **j != i) {
                let said = to.entry(*j).or_default();
                *said = said.max(s.min(1.0));
            }
        }
        let mut to: Vec<(usize, f64)> = to.into_iter().filter(|t| t.1 > 0.0).collect();
        to.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        to.truncate(TIES);
        let top = to.first().map_or(1.0, |t| t.1);
        to.into_iter().map(|(j, s)| (j, s / top)).collect()
    };
    let mut out = vec![BTreeMap::new(); me.len()];
    for i in 0..me.len() {
        for (j, s) in strongest(i) {
            *out[i].entry(j).or_insert(0.0) += s / 2.0;
            *out[j].entry(i).or_insert(0.0) += s / 2.0;
        }
    }
    out
}

/// Where they begin: where they were, else where their ties lead, else on two axes that tell the areas apart.
fn begin(ties: &[BTreeMap<usize, f64>], before: &[Option<(f64, f64)>]) -> Vec<(f64, f64)> {
    let was = |i: usize| before.get(i).copied().flatten();
    if ties.iter().enumerate().any(|(i, _)| was(i).is_some()) {
        let beside = |i: usize| {
            let known = ties[i].iter().filter_map(|(j, s)| Some((was(*j)?, *s)));
            let (x, y, all) =
                known.fold((0.0, 0.0, 0.0), |(x, y, all), (at, s)| (at.0.mul_add(s, x), at.1.mul_add(s, y), all + s));
            if all > 0.0 { (x / all, y / all) } else { (0.0, 0.0) }
        };
        return (0..ties.len()).map(|i| was(i).unwrap_or_else(|| nudged(beside(i), i))).collect();
    }
    let (first, second) = axes(ties);
    ranks(&first).into_iter().zip(ranks(&second)).enumerate().map(|(i, at)| nudged(at, i)).collect()
}

/// No two on the very same spot: they couldn't be pushed apart.
fn nudged((x, y): (f64, f64), i: usize) -> (f64, f64) {
    let turn = as_f64(i) * 2.399_963;
    (0.05_f64.mul_add(turn.cos(), x), 0.05_f64.mul_add(turn.sin(), y))
}

/// Two numbers for each artist that are alike for those tied together: the slowest ways a wave runs over the ties.
fn axes(ties: &[BTreeMap<usize, f64>]) -> (Vec<f64>, Vec<f64>) {
    let n = ties.len();
    let weight: Vec<f64> = ties.iter().map(|t| t.values().sum::<f64>() + 0.001).collect();
    let still: Vec<f64> = weight.iter().map(|w| w.sqrt()).collect();
    let mut found: Vec<Vec<f64>> = vec![unit(still)];
    for axis in 0..2_usize {
        let mut v: Vec<f64> = (0..n).map(|i| (as_f64(i) * 1.7 + as_f64(axis)).sin()).collect();
        for _ in 0..400 {
            let mut next: Vec<f64> = (0..n)
                .map(|i| {
                    let from = ties[i].iter().map(|(j, s)| s * v[*j] / (weight[i] * weight[*j]).sqrt()).sum::<f64>();
                    f64::midpoint(from, v[i])
                })
                .collect();
            for f in &found {
                let along: f64 = f.iter().zip(&next).map(|(a, b)| a * b).sum();
                next.iter_mut().zip(f).for_each(|(x, a)| *x -= along * a);
            }
            v = unit(next);
        }
        found.push(v);
    }
    let on = |k: usize| found[k].iter().zip(&weight).map(|(x, w)| x / w.sqrt()).collect();
    (on(1), on(2))
}

fn unit(v: Vec<f64>) -> Vec<f64> {
    let long = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if long > 0.0 { v.into_iter().map(|x| x / long).collect() } else { v }
}

/// Each number's place among them all, spread over the square: no lump in the middle, no strays.
fn ranks(v: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by(|a, b| v[*a].total_cmp(&v[*b]).then(a.cmp(b)));
    let mut out = vec![0.0; v.len()];
    for (rank, i) in order.into_iter().enumerate() {
        out[i] = as_f64(rank) / as_f64(v.len()) * 2.0 * BEGIN - BEGIN;
    }
    out
}

/// Ties pull, everybody pushes, and the middle holds them together.
fn step(at: &mut [(f64, f64)], ties: &[BTreeMap<usize, f64>], cool: f64) {
    let force = |i: usize| -> (f64, f64) {
        let (x, y) = at[i];
        let (mut fx, mut fy) = (-0.06 * x, -0.06 * y);
        for (j, (ox, oy)) in at.iter().enumerate().filter(|(j, _)| *j != i) {
            let (dx, dy) = (x - ox, y - oy);
            let far = dx.mul_add(dx, dy * dy) + 1e-4;
            let r = far.sqrt();
            let pull = ties[i].get(&j).map_or(0.0, |s| s * r.ln_1p() * 2.2);
            let f = ((6.0 / far).min(4.0) - pull) / r;
            fx = f.mul_add(dx, fx);
            fy = f.mul_add(dy, fy);
        }
        (fx, fy)
    };
    let moves: Vec<(f64, f64)> = (0..at.len()).map(force).collect();
    for (a, (fx, fy)) in at.iter_mut().zip(moves) {
        let strong = fx.hypot(fy) + 1e-9;
        let by = (strong * 0.15).min(1.2_f64.mul_add(cool, 0.02)) / strong;
        a.0 = fx.mul_add(by, a.0);
        a.1 = fy.mul_add(by, a.1);
    }
}

/// Push circles that touch apart. Whether any did.
fn apart(at: &mut [(f64, f64)], radius: &[f64]) -> bool {
    let mut any = false;
    for i in 0..at.len() {
        for j in i + 1..at.len() {
            let (dx, dy) = (at[i].0 - at[j].0, at[i].1 - at[j].1);
            let r = dx.hypot(dy).max(0.01);
            let over = radius[i] + radius[j] + GAP - r;
            if over > 0.01 {
                any = true;
                let by = over * 0.5 / r;
                at[i].0 = dx.mul_add(by, at[i].0);
                at[i].1 = dy.mul_add(by, at[i].1);
                at[j].0 = dx.mul_add(-by, at[j].0);
                at[j].1 = dy.mul_add(-by, at[j].1);
            }
        }
    }
    any
}

/// The group each belongs to: again and again the one most of its ties go to.
fn areas(ties: &[BTreeMap<usize, f64>]) -> Vec<usize> {
    let mut of: Vec<usize> = (0..ties.len()).collect();
    for _ in 0..ASKED {
        let mut moved = false;
        for i in 0..of.len() {
            let mut said: BTreeMap<usize, f64> = BTreeMap::new();
            for (j, s) in &ties[i] {
                *said.entry(of[*j]).or_default() += s;
            }
            let own = said.get(&of[i]).copied().unwrap_or(0.0);
            let best = said.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
            if let Some((group, _)) = best.filter(|b| b.1 > own) {
                moved = true;
                of[i] = group;
            }
        }
        if !moved {
            break;
        }
    }
    settled(ties, joined(ties, of))
}

/// Whoever is left alone goes where most of their ties go: someone near to a bit of everything belongs to no group by
/// more than chance, and is no area by themselves.
fn settled(ties: &[BTreeMap<usize, f64>], of: Vec<usize>) -> Vec<usize> {
    let mut many: BTreeMap<usize, usize> = BTreeMap::new();
    for g in &of {
        *many.entry(*g).or_default() += 1;
    }
    let with = |g: &usize| many.get(g).is_some_and(|n| *n > 1);
    let mut out = of.clone();
    for (i, g) in out.iter_mut().enumerate().filter(|(_, g)| !with(g)) {
        let mut said: BTreeMap<usize, f64> = BTreeMap::new();
        for (j, s) in ties[i].iter().filter(|(j, _)| with(&of[**j])) {
            *said.entry(of[*j]).or_default() += s;
        }
        if let Some((best, _)) = said.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))) {
            *g = best;
        }
    }
    out
}

/// Asking alone leaves a group in pieces. The two pieces with the most ties between them, beyond what chance would
/// give their sizes, become one, until no two have more than that (Newman's modularity).
fn joined(ties: &[BTreeMap<usize, f64>], mut of: Vec<usize>) -> Vec<usize> {
    let mut size: BTreeMap<usize, f64> = BTreeMap::new();
    let mut between: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for (i, t) in ties.iter().enumerate() {
        for (j, s) in t {
            *size.entry(of[i]).or_default() += s;
            if of[i] < of[*j] {
                *between.entry((of[i], of[*j])).or_default() += s;
            }
        }
    }
    let all: f64 = size.values().sum();
    loop {
        let gain = |((a, b), s): (&(usize, usize), &f64)| (s - size[a] * size[b] / all, *a, *b);
        let best = between.iter().map(gain).max_by(|x, y| x.0.total_cmp(&y.0).then((y.1, y.2).cmp(&(x.1, x.2))));
        let Some((_, stays, goes)) = best.filter(|b| b.0 > 1e-9) else { return of };
        of.iter_mut().filter(|g| **g == goes).for_each(|g| *g = stays);
        let grown = size.remove(&goes).unwrap_or(0.0);
        *size.entry(stays).or_default() += grown;
        let mut next: BTreeMap<(usize, usize), f64> = BTreeMap::new();
        for ((a, b), s) in between {
            let named = |g: usize| if g == goes { stays } else { g };
            let (a, b) = (named(a), named(b));
            if a != b {
                *next.entry((a.min(b), a.max(b))).or_default() += s;
            }
        }
        between = next;
    }
}

#[expect(clippy::cast_precision_loss, reason = "a place in a list of some hundred")]
const fn as_f64(n: usize) -> f64 {
    n as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three groups of twenty: each is near ten others of its own, and the first of each to the next group's.
    fn world() -> (Vec<u32>, Vec<u64>, Vec<Vec<Near>>) {
        let me: Vec<u64> = (0..60).collect();
        let near = me
            .iter()
            .map(|i| {
                let group = i / 20 * 20;
                let mut list: Vec<Near> =
                    (1..=10).map(|k| (group + (i + k * 3) % 20, 0.5)).filter(|n| n.0 != *i).collect();
                if i % 20 == 0 {
                    list.push(((i + 20) % 60, 0.2));
                }
                list
            })
            .collect();
        ((0..60).map(|i| 1 + (i * 37) % 200).collect(), me, near)
    }

    fn far(a: &Spot, b: &Spot) -> f64 {
        (a.x - b.x).hypot(a.y - b.y)
    }

    #[test]
    fn one_more_finds_the_nearest_free_place() {
        assert!((beside(&[], (3.0, 4.0), 0.4).0 - 3.0).abs() < 1e-9, "nobody is in the way");
        let there = [(0.0, 0.0, 1.0), (2.5, 0.0, 1.0)];
        let (x, y) = beside(&there, (0.0, 0.0), 0.4);
        assert!(there.iter().all(|(a, b, r)| (x - a).hypot(y - b) >= r + 0.4 + GAP));
        assert!(x.hypot(y) < 2.0, "{x} {y}");
    }

    #[test]
    fn who_belongs_together_stands_together_and_nobody_on_another() {
        let (plays, me, near) = world();
        let map = lay_out(&plays, &me, &near, &[]);
        assert_eq!(map.len(), 60);
        let mut own = (0.0, 0);
        let mut others = (0.0, 0);
        for i in 0..60 {
            for j in i + 1..60 {
                let d = far(&map[i], &map[j]);
                assert!(d > map[i].radius + map[j].radius, "{i} and {j} touch");
                let sum = if i / 20 == j / 20 { &mut own } else { &mut others };
                *sum = (sum.0 + d, sum.1 + 1);
            }
        }
        let (own, others) = (own.0 / f64::from(own.1), others.0 / f64::from(others.1));
        assert!(others > own * 1.5, "of a group {own}, of others {others}");
        let areas: std::collections::BTreeSet<usize> = map.iter().map(|s| s.area).collect();
        assert_eq!(areas.len(), 3);
        assert!((0..60).all(|i| map[i].area == map[i / 20 * 20].area));
        // Played most, drawn largest.
        let most = (0..60).max_by_key(|i| plays[*i]).unwrap();
        assert!(map.iter().all(|s| s.radius <= map[most].radius));
        assert_eq!(map, lay_out(&plays, &me, &near, &[]), "the same music, the same map");
    }

    #[test]
    fn a_new_map_leaves_everybody_about_where_they_were() {
        let (mut plays, mut me, mut near) = world();
        let first = lay_out(&plays, &me, &near, &[]);
        let mut before: Vec<Option<(f64, f64)>> = first.iter().map(|s| Some((s.x, s.y))).collect();
        // Somebody new, near the first group.
        plays.push(50);
        me.push(99);
        near.push(vec![(1, 0.9), (2, 0.9), (3, 0.9)]);
        before.push(None);
        let next = lay_out(&plays, &me, &near, &before);
        let wide = first.iter().flat_map(|a| first.iter().map(move |b| far(a, b))).fold(0.0, f64::max);
        for (a, b) in first.iter().zip(&next) {
            assert!(far(a, b) < wide / 6.0, "moved by {} of {wide}", far(a, b));
        }
        assert_eq!(next[60].area, next[1].area);
        assert!(far(&next[60], &next[1]) < far(&next[60], &next[21]));
    }

    #[test]
    fn whoever_is_near_to_everything_joins_the_most_and_strangers_stay_alone() {
        let to = |all: &[(usize, f64)]| all.iter().copied().collect::<BTreeMap<_, _>>();
        // Two pairs, one who knows both, and one nobody knows.
        let ties = [
            to(&[(1, 0.9), (4, 0.2)]),
            to(&[(0, 0.9)]),
            to(&[(3, 0.9), (4, 0.3)]),
            to(&[(2, 0.9)]),
            to(&[(0, 0.2), (2, 0.3)]),
            to(&[]),
        ];
        assert_eq!(settled(&ties, vec![0, 0, 2, 2, 4, 5]), [0, 0, 2, 2, 2, 5]);
    }

    #[test]
    fn a_small_or_unknown_taste_has_a_map_too() {
        assert_eq!(lay_out(&[], &[], &[], &[]), []);
        let alone = lay_out(&[3], &[7], &[vec![]], &[]);
        assert_eq!((alone.len(), alone[0].area), (1, 0));
        let strangers = lay_out(&[3, 0, 9], &[1, 2, 3], &[vec![], vec![], vec![]], &[]);
        assert!(strangers.iter().all(|s| s.x.is_finite() && s.y.is_finite()));
        assert!(far(&strangers[0], &strangers[1]) > strangers[0].radius + strangers[1].radius);
    }
}
