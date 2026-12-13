# 14. Shuffle: prior art

The question (owner, session 012, 2026-12-11): shuffle is several pickable **algorithms**, and the
design pass is about the shuffler itself. The three chosen ones are pure random (Fisher–Yates),
spread/balanced (artists and albums spread apart) and weighted by taste (loves and high ratings up,
hated and shuffle-excluded never, recently played down). Album/grouped shuffle was not chosen.
The queue around it is Spotify's two-layer model: a context plus the user's own queue, which is
never shuffled.

This note is the survey. The design that uses it is [design/SHUFFLE.md](../design/SHUFFLE.md).
Number 13 is left free for phase B's discovery survey, which ROADMAP already names.

Research date: 2026-12-11. "Unverified" means no primary source was read for the claim.

## Summary: what chorus takes and avoids

| Source | Licence | Taken | Avoided |
|---|---|---|---|
| Spotify, "How to shuffle songs?" (2014) | blog post (design) | per-artist positions spread evenly with a random offset and a small jitter, merged by position ("dithering"); the same again for albums inside an artist | nothing; it is the core of chorus's spread algorithm |
| Spotify, "Fewer Repeats" (2025) | blog post (design) | recency as an input; a score that measures freshness | best-of-M random orders: measured weaker than weighting at equal cost to explain, and the order is not explainable per track |
| Martin Fiedler, Balanced Shuffle (2007) | blog post (design; no licence stated for the tool, so no code) | padding groups to equal length and merging column by column, measured as an alternative | it as the default: on the owner's library it spreads albums inside one artist worse (below) |
| iTunes 5 "Smart Shuffle" (2005), Apple's statements | proprietary (design only) | the lesson: people want shuffle to *feel* random, which means less clustering than true random | a single "more/less likely" slider that mixes the algorithms; chorus names them |
| MPD `random` vs `shuffle`, priorities | GPL-2.0-or-later (design only) | a separate play order over an unchanged queue (MPD's `order` array): turning random off restores the queue order; new songs go to a random place in the unplayed part; priorities first | reshuffling the whole order on every add |
| mpv `playlist-shuffle` / `playlist-unshuffle` | GPL-2.0-or-later / LGPL (design only) | the need for un-shuffle | an un-shuffle that works only once: chorus keeps the context order, so "off" always works |
| tuna (the owner's old player) | ours | `r` shuffles while the current track keeps playing | a destructive one-shot shuffle (mpv's) with no way back and no second order |
| Clementine / Strawberry | GPL-3.0 (design only) | modes beside repeat modes; a virtual index list over the playlist; current item moved to the front when shuffle starts | "inside album" and "albums" modes (the owner did not choose grouped shuffle) |
| foobar2000 playback orders | proprietary (design only) | "Random" (may repeat) is not "Shuffle (tracks)" (a permutation): chorus's shuffles are always permutations | album/directory shuffles |
| Winamp "shuffle morph rate" | proprietary source-available (design only) | a new order on each repeat pass | partial re-shuffles by percentage |
| YouTube Music, Navidrome, Subsonic | proprietary / GPL-3.0 / spec | the Subsonic play-queue endpoints as the cross-client contract; `getRandomSongs` is a server-side random sample, not a shuffle | — |
| Perception literature | papers | the target: fewer clusters than chance (gambler's fallacy, clustering illusion) | treating "feels random" as a reason to drop uniform random: the owner chose it as one algorithm |
| Efraimidis–Spirakis (2006), A-Res / exponential keys | paper | weighted random permutation as one sort over keys `-ln(U)/w` | rejection-sampling or repeated `WeightedIndex` draws (O(n²) or with replacement) |
| rand (`SliceRandom`, `seq::index::sample_weighted`, `WeightedIndex`) | MIT OR Apache-2.0 | the trait vocabulary (`RngCore`, `SeedableRng`) | its shuffle and range sampling as the *definition* of a stored order: their output values may change between 0.x releases |
| rand_pcg (Pcg64Mcg) | MIT OR Apache-2.0 | a small seeded generator with a fixed output stream, already in Cargo.lock | ChaCha: cryptographic strength is not needed and costs more |
| proptest | MIT OR Apache-2.0 | property tests (already in the workspace) | — |

## Spotify

### "How to shuffle songs?" (February 2014)
Spotify's engineering blog, [engineering.atspotify.com/2014/02/how-to-shuffle-songs](https://engineering.atspotify.com/2014/02/how-to-shuffle-songs).
Secondary coverage names Lukáš Poláček as the author ([TechXplore, 2015](https://techxplore.com/news/2015-02-spotify-random-shuffle-mortals.html)).
- Spotify had used Fisher–Yates since launch. Users complained that the same artist played twice
  in a row and called the shuffle "not random". The post points at the gambler's fallacy: true
  randomness produces clusters, and people read them as a pattern.
- The fix borrows from image **dithering** (Floyd–Steinberg spreads colour error so that no
  clusters form). Each artist's songs are spread roughly evenly along the playlist: with `k`
  songs, they are about `1/k` apart, start at a random offset in `[0, 1/k)`, and each gets a small
  random jitter. The songs of one artist are shuffled among themselves first. All songs are then
  merged by their position. The same idea is suggested again for albums, so that songs from one
  album don't land close together.
- **Taken:** this is chorus's spread algorithm, applied as a hierarchy: artists, then albums
  inside an artist (design/SHUFFLE.md §Spread). The exact jitter values of the post were not
  copied (there is no code to copy); chorus's constants were picked by measurement.

### "Fewer Repeats" (November 2025)
[Newsroom, 2025-11-13](https://newsroom.spotify.com/2025-11-13/shuffle-update-fewer-repeats/) and the engineering post
[Shuffle: making random feel more human](https://engineering.atspotify.com/2025/11/shuffle-making-random-feel-more-human).
- The default for Premium listeners since November 2025; "Standard" stays available in settings.
- Standard sorts the tracks by random values from a Mersenne Twister with a random seed (a uniform
  shuffle).
- Fewer Repeats generates **several** random orders, scores each for freshness, and keeps the
  freshest. Tracks lose points when they were played recently and sit early in the order. It looks
  at plays in that playlist and across Spotify. The post says the randomness itself is unchanged.
  No weights or measurements are published.
- **Measured on the owner's library** (design/SHUFFLE.md §Measured): keeping the best of 8 random
  orders lowers the tracks played in the last 3 days among the first 100 from 0.99 to 0.29; the
  weighted algorithm with a 7-day recency constant reaches 0.27 at the cost of one shuffle, and it
  also carries loves and ratings.
- **Taken:** recency as an input to the weighted algorithm; "freshness of the first 100" as a
  metric. **Avoided:** best-of-M as the mechanism: M times the work, and no per-track answer to
  "why is this here?" (DESIGN-UI.md innovation 7).

### Smart Shuffle (2023)
Spotify's Smart Shuffle mixes recommendations into a shuffled playlist. In chorus that is radio
(M9) continuing a context, not a shuffle algorithm; it is out of scope here.

## Martin Fiedler: Balanced Shuffle (May 2007)
[keyj.emphy.de/balanced-shuffle](https://keyj.emphy.de/balanced-shuffle/).
- Tracks are split into logical groups (he prefers folders to genre tags), recursively.
- Every group is shuffled, then padded with dummy tracks to the length of the longest group. The
  real tracks are placed one per segment of length `n/k` with ±10 % noise, and the whole row is
  rotated by a random offset.
- Columns are merged one by one: the real tracks of a column are shuffled and appended. If a
  column's first track is from the same group as the last appended one, it moves to the column's
  end.
- He reports that a plain shuffle of 32 tracks showed a bad pattern in about 80 % of his trials,
  and that his tool shuffled almost 700 tracks in about a second (2007 hardware).
- No metric is formal, and no licence is stated, so nothing was copied.
- **Measured on the owner's library** (design/SHUFFLE.md §Measured): as good as dithering between
  artists (no adjacent pairs), but worse inside one artist's albums: in the largest artist's 155
  tracks, 49 % of 10-track windows repeat an album against 13 % for dithering, and the mean
  closest-repeat distance is 0.52 of the ideal against 0.81. **Avoided** as the default for that
  reason.

## Apple: iTunes and the iPod
- iTunes 5 (2005) added a "Smart Shuffle" slider: more or less likely to play songs by the same
  artist or from the same album in a row. Steven Levy's *The Perfect Thing* (2006) tells how iPod
  shuffle drew "it's not random" complaints and quotes Steve Jobs on making it "less random to
  make it feel more random" (unverified: secondary sources only).
- Apple Music today has one shuffle and no published algorithm.
- **Taken:** the lesson. **Avoided:** one slider whose meaning is hidden; chorus names its
  algorithms and shows which one is on.

## MPD
MPD's protocol documentation ([mpd.readthedocs.io](https://mpd.readthedocs.io/en/latest/protocol.html)).
- `shuffle [START:END]` permanently reorders the queue. `random 1` leaves the queue alone and plays
  it in a random **order**: MPD keeps a separate `order` array over the queue's items. Turning
  random off goes back to the queue order.
- A song added while random is on is put at a random place in the not-yet-played part of the
  order. `prio`/`prioid` give songs a priority, and higher priorities are played first in random
  mode.
- **Taken:** the split between the list (chorus's context order) and the play order (the stored
  permutation), and inserting at a random place in the unplayed part (design/SHUFFLE.md §Tracks
  added mid-play). MPD is GPL-2.0-or-later, compatible with AGPL-3.0, but only the design was used.

## mpv
mpv's input commands: `playlist-shuffle` shuffles the playlist; `playlist-unshuffle` tries to revert
the previous `playlist-shuffle` and works only once. The `--shuffle` option shuffles at start.
- **Avoided:** reversal as an afterthought. chorus never loses the context order, so "shuffle off"
  is exact every time.

## tuna (the owner's old player)
`r` shuffles the queue while the current track keeps playing: tuna sends mpv's `playlist-shuffle`,
then reads the new order back over the same connection so its own list can't drift. One algorithm,
destructive, no way back, no second shuffle per repeat pass.
- **Taken:** the current track keeps playing when shuffle turns on (it becomes the first entry of
  the order); `r` stays the TUI key.
- **Avoided:** two queues (tuna's list and mpv's playlist, research/07 lesson 1) and losing the
  original order.

## Clementine and Strawberry
Both (GPL-3.0) have shuffle modes beside repeat modes: off, all, inside album, albums. The
playlist keeps a list of "virtual" indices; shuffling reorders that list and, when a song is
playing, moves it to the front. Design only.
- **Taken:** the virtual index (chorus's permutation over context indices).
- **Avoided:** the album modes, which the owner did not choose.

## foobar2000
Its playback orders are Default, Repeat (playlist), Repeat (track), Random, Shuffle (tracks),
Shuffle (albums) and Shuffle (directories). "Random" picks the next track at random and may repeat;
"Shuffle (tracks)" plays a permutation. Proprietary: design only.
- **Taken:** every chorus shuffle is a permutation of the context: in one pass each track plays at
  most once (weighted moves favourites earlier, it never repeats them).

## Winamp
Winamp's preferences have a "shuffle morph rate": the percentage of the list re-shuffled on each
pass of a repeating playlist. Its source became available in 2024 under a restrictive licence that
is not open source, so design only.
- **Taken:** repeat-all gets a new order on each pass. **Avoided:** partial re-shuffles: a new
  full permutation with a boundary rule is simpler and measured (design/SHUFFLE.md §Repeat-all).

## YouTube Music
Shuffle and "shuffle all" exist; there is no public description of the algorithm. Nothing taken.

## Navidrome and the Subsonic API
- Navidrome's server leaves the play order to clients. `getRandomSongs` returns a server-side
  random sample (with filters), which is radio-like, not a shuffle of a context.
- `savePlayQueue` / `getPlayQueue` (Subsonic 1.12) store a flat list of song ids, the current id
  and a position in milliseconds, for moving between apps. Duplicate songs in a queue are
  ambiguous by id, which is why OpenSubsonic added the `indexBasedQueue` extension
  (`savePlayQueueByIndex`, `getPlayQueueByIndex`, with a 0-based current index)
  ([OpenSubsonic docs](https://opensubsonic.netlify.app/docs/endpoints/getplayqueuebyindex)).
- **Taken:** the mapping in design/SHUFFLE.md §Subsonic: chorus's two layers flatten into that
  list; what is lost is listed there.

## The perception literature
- **Gambler's fallacy:** after a run, people expect the other outcome, as if chance corrected
  itself (Tversky & Kahneman, "Belief in the law of small numbers", *Psychological Bulletin*, 1971).
- **Clustering illusion / hot hand:** people see streaks in random sequences and judge truly random
  sequences as too clustered (Gilovich, Vallone & Tversky, "The hot hand in basketball", *Cognitive
  Psychology*, 1985). Later work (Miller & Sanjurjo, *Econometrica*, 2018) found a bias in the
  original hot-hand statistics, but the perception result that matters here (people expect more
  alternation than chance produces) stands.
- **What it means for a shuffle:** the number of adjacent same-artist pairs in a uniform shuffle is
  about `Σ k(k−1)/n` (`k` per artist, `n` tracks): 30.5 in the owner's 2,729-track library. Each
  one reads as "the shuffle is broken". The spread algorithm's targets come from this: zero
  avoidable adjacent pairs, and a closest repeat near the ideal distance `n/k`.

## Weighted sampling without replacement
- Pavlos S. Efraimidis and Paul G. Spirakis, "Weighted random sampling with a reservoir",
  *Information Processing Letters* 97(5), 2006, pp. 181–185,
  [doi:10.1016/j.ipl.2005.11.003](https://doi.org/10.1016/j.ipl.2005.11.003). Algorithm A-Res gives
  each item the key `u^(1/w)` (`u` uniform in (0, 1)) and keeps the largest. Sorting **all** items
  by that key gives a weighted random permutation that has the same distribution as drawing items one
  at a time with probability proportional to weight, without replacement ("successive sampling").
- The same thing in a numerically kinder form: key `-ln(u)/w`, ascending. This is an exponential
  race: each item's key is an exponential variable with rate `w`. Two properties chorus uses:
  1. P(item `i` comes first) = `w_i / Σw` exactly. This is the fairness test.
  2. **Memoryless:** given the items already played, the order of the rest is again a weighted
     permutation of the rest. Re-drawing the unplayed tail (after an edit) therefore keeps the
     distribution exact.
- Weight 0 means "never": the item gets no key and is left out, which is what the owner asked for
  hated and excluded songs.

## Rust crates
- **rand** (MIT OR Apache-2.0): `SliceRandom::shuffle` (Fisher–Yates), `rand::seq::index::sample`
  and `sample_weighted` (documented as Efraimidis–Spirakis), `distr::weighted::WeightedIndex`
  (draws with replacement, so it is not a permutation). rand lists "value-breaking" changes in its
  changelog between 0.x releases: the same seed can give another order after an upgrade. Several
  rand versions already sit in Cargo.lock through dependencies.
- **rand_pcg** (MIT OR Apache-2.0), `Pcg64Mcg`: a small, fast generator whose output stream for a
  seed is fixed by the PCG definition; it is in Cargo.lock already.
- **rand_chacha** (MIT OR Apache-2.0): also stable streams, but slower; cryptographic strength isn't
  needed for a shuffle.
- **proptest** (MIT OR Apache-2.0): already the workspace's property-test library.
- **Decision** (design/SHUFFLE.md §Determinism): chorus-domain owns the shuffle code. The generator is
  `rand_pcg::Pcg64Mcg`; Fisher–Yates and the bounded integer draw are ours (about 15 lines), so a
  stored seed means the same order forever. A golden-vector test pins it. The stored permutation,
  not the seed, is what devices play, so even a deliberate algorithm change can't reorder a queue
  in flight.

_Written in session-012 — 2026-12-11 (shuffle design)._
