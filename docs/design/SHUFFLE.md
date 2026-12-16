# Shuffle and the two-layer queue

Design (session 012, 2026-12-11). **Built so far (session 013): G-150, the three algorithms in `chorus-domain/src/shuffle.rs`** (pure seeded functions, the no-adjacent pass, the repeat-all boundary rule, `Weight`, the golden vector and the property/statistical tests); **and the two-layer queue in `chorus-domain/src/queue.rs`** (context + user queue, `PlayContext`/`Advance`/`Previous`/`SetShuffle`/`ClearUserQueue`, promotion by `Move`, the v1 read path, `QueueDto.state` carrying the whole document so clients replay edits exactly; 16 tests incl. a proptest over every op). **Not yet:** the server's track facts for spread and weighted (it applies with `NoFacts` today: each track its own artist, neutral weights) [G-152], the web [G-155] (Subsonic's play queue: built in session 017, G-153); the
work is registered in [GAPS.md](../GAPS.md) under G-015, G-113 and G-150 to G-156
(§Registered gaps). The prior-art survey is
[research/14-shuffle.md](../research/14-shuffle.md).

## The owner's decisions (2026-12-11)
- **The queue is Spotify's two-layer queue.** There is a **context** (an album, a playlist, an
  artist, a search result, the library…) and the **user queue** on top of it.
  - "Play next" puts tracks at the front of the user queue; "Add to queue" puts them at its end.
  - The user queue plays before the rest of the context.
  - Starting a new context empties it, "Play next" songs included (owner, 2026-12-16; it survived before).
  - It is never shuffled.
- **Shuffle is several algorithms, pickable.** The design pass is about the shuffler itself, with
  prior art and measurable tests, not the plumbing.
  1. **Pure random:** a uniform Fisher–Yates permutation.
  2. **Spread (balanced):** artists, and albums, spread apart.
  3. **Weighted by taste:** loved and highly rated songs come earlier; hated and shuffle-excluded
     songs never play; recently played songs move toward the end.
- **Album or grouped shuffle was not chosen.**
- **Order of work after the debt pass:** shuffle and the queue model come first, then offline
  downloads, sort options, recently/most played and smart playlists.

Earlier decisions this design respects:
- **One queue per user (Connect, 2026-12-08).** Devices take turns playing it, and every device
  sees the same queue.
- **The per-user "exclude from shuffle/radio" flag** sits on a song, an album or an artist
  (schema scope `shuffle_radio`).
- **Ratings are 5 stars,** separate from love and hate.
- **Offline queue edits are intents,** replayed on the server's queue (client-core `queue_sync`).

## Contents
1. [What a shuffle is in chorus](#what-a-shuffle-is-in-chorus)
2. [The three algorithms](#the-three-algorithms)
3. [Behaviour shared by all three](#behaviour-shared-by-all-three)
4. [Measured on the owner's library](#measured)
5. [Tests](#tests)
6. [The two-layer queue](#the-two-layer-queue)
7. [Weighted-shuffle inputs: exact formulas](#weighted-shuffle-inputs)
8. [Questions for the owner](#questions-for-the-owner)
9. [Registered gaps](#registered-gaps-g-015)

## What a shuffle is in chorus
A shuffle is a **permutation of the context**, stored next to the context's own order:
- **Every algorithm makes a permutation.** In one pass, each track plays at most once.
  - Pure random and spread include every track except the shuffle-excluded ones.
  - Weighted also leaves out the hated ones.
  - Weights move favourites earlier; they never make a song repeat. This follows foobar2000's line
    between "Random", which may repeat, and "Shuffle", which is a permutation.
- **The context order is never changed.** Turning shuffle off goes back to it, so "off" is exact
  every time. This is the same split as MPD's `order` array and Clementine's virtual indices.
- **Only the context is shuffled,** never the user queue (the owner's rule).
- **The permutation is computed once, stored in the server's queue, and played by every device.**
  - Devices never recompute it.
  - The seed is stored too, so a test or a debugging session can reproduce any order.
  - Repeat-all derives the next pass from the seed (§Repeat-all).
- **The shufflers are pure functions in `chorus-domain`,** in a new `shuffle` module. They do no
  I/O and read no clock. Taste comes in as numbers (§Weighted-shuffle inputs), so the same code
  runs on the server, in client-core offline, and in tests.

```rust
// chorus-domain::shuffle (sketch)
pub enum Algorithm { Random, Spread, Weighted }              // wire_enum: "random" | "spread" | "weighted"
pub struct Seed(pub u64);
pub struct Item { pub entry: EntryId, pub artist: ArtistKey, pub album: AlbumKey, pub weight: Weight }
pub struct Weight(f32);                                       // finite, >= 0; 0 = never (constructor checks)
pub fn shuffle(algo: Algorithm, items: &[Item], first: Option<EntryId>, seed: Seed, cycle: u32) -> Vec<EntryId>;
```

`Weight` is a newtype whose constructor refuses NaN, infinities and negatives, so a broken formula
can't reach the race. `first` is the track that must come first: the one playing when shuffle is
turned on, or the one the user tapped.

## The three algorithms

### Determinism (all three)
- **Generator:** `rand_pcg::Pcg64Mcg` (MIT OR Apache-2.0, already in Cargo.lock).
  - Each pass seeds it with `seed_from_u64(seed ^ cycle.wrapping_mul(0x9E37_79B9_7F4A_7C15))`
    (the golden-ratio constant splits passes apart).
  - Our own bounded draw: Lemire's multiply-shift with rejection.
  - Our own Fisher–Yates loop.
  - Why not rand's `shuffle`: rand may change its output values between 0.x releases
    (research/14 §Rust crates). A stored seed must mean the same order forever.
  - A golden-vector test pins the stream: seed 42 over 0..10 gives one fixed array.
- **The seed comes from the client** that sends the edit (64 random bits). A queued offline intent
  therefore gives the same order when the server replays it, as long as the inputs are the same
  (§Connect).
- **Floating point:** only weighted uses floats, for `ln` and a division. Platform `libm`s can
  differ in the last bit, which could swap two nearly tied keys. That is harmless:
  - devices play the server's stored permutation;
  - only a provisional offline order could differ, and the server's answer replaces it.

### 1. Pure random
- **Input:** the context's entries, minus the shuffle-excluded ones (§Exclusions in an explicit
  context); `first`; the seed.
- **Pseudocode:**
  ```
  rng = Pcg64Mcg(seed, cycle)
  rest = items without `first`
  for i in (1..len(rest)).rev():            # Fisher–Yates (Durstenfeld)
      j = bounded(rng, i + 1)               # uniform in 0..=i, Lemire with rejection
      swap(rest[i], rest[j])
  return [first] + rest  if first else rest
  ```
- **Complexity:** O(n) time, O(n) space. 10,000 entries take well under a millisecond in Rust (the
  Python simulation takes 8 ms for 2,729).
- **Small sets:**
  - 0 tracks: empty;
  - 1 track: itself;
  - 2 tracks: either order with probability ½ (measured; §Measured).
- **One-artist sets:** nothing special; the order is uniform.
- **Why uniform still matters:** it is the honest "true shuffle" that Spotify's community asked to
  keep, and the yardstick for the other two.

### 2. Spread (balanced)
The goal: no artist twice in a row when that can be avoided, and each artist's songs about `n/k`
apart; inside an artist, its albums spread the same way.
- **Inputs:**
  - entries, without the shuffle-excluded ones;
  - per entry, an artist key: the track's first credited artist, so a various-artists compilation
    spreads by its real artists;
  - per entry, an album key: the release group, so two editions count as one album;
  - `first`, the seed.
- **Pseudocode:** Spotify-2014 dithering as a hierarchy, then a constrained greedy pass:
  ```
  spread(items, levels=[artist, album]):
      if levels empty or len(items) <= 1: return fisher_yates(items)
      groups = items grouped by levels[0]
      if one group: return spread(items, levels[1:])     # one artist → spread its albums; one album → random
      placed = []
      for g in groups:
          inner = spread(g, levels[1:])                   # this artist's songs, albums already spread
          k = len(inner); off = U(0, 1/k)
          for i, t in enumerate(inner):
              placed.push((off + i/k + U(-J, J)/k, U(0,1), t))   # J = 0.1 (jitter); second key breaks ties
      return [t for (_, _, t) in sort(placed)]

  no_adjacent(seq, key=artist):                           # the constrained greedy pass
      out = []; left = counts of key in seq
      while seq not empty:
          m = len(seq); (top, c) = most frequent key left
          if 2c > m + 1 or (2c == m + 1 and top != key(out.last)):
              pick = first t in seq with key(t) == top         # forced: otherwise a run becomes unavoidable later
          else:
              pick = first t in seq with key(t) != key(out.last), else seq[0]
          move pick from seq to out
      return out

  order = no_adjacent(spread(items))
  if first: move `first` to the front, then run no_adjacent over the rest with out = [first]
  ```
- **What the greedy pass guarantees:** it reaches the **fewest adjacent same-artist pairs
  possible**, `max(0, 2·k_max − n − 1)`. Elsewhere it keeps the dithered order: on the owner's
  library the mean displacement was 0.000 positions, because dithering already left no conflicts.
  - It was added after measurement. Plain dithering, a forward swap repair, and a swap repair
    searching both ways all left 1 to 7 *avoidable* adjacent pairs in 3–4 % of 30,000 random small
    groupings.
  - The greedy pass left none (§Measured).
- **Complexity:** O(n log n) for the sort. The greedy pass is O(n·g) in the worst case, where `g`
  is the number of distinct artists. In practice it is O(n), because it almost always takes the
  first remaining track.
  - Python, unoptimised: 47 ms for the owner's 2,729 tracks.
  - Rust is expected under a few milliseconds for 10,000.
- **Small and degenerate sets:**
  - 1 or 2 tracks: random.
  - One artist (an artist page): falls to the album level, and the no-adjacent pass then keys on the album (built that way: dithering alone left an adjacent album pair at some seeds, found by `spread_one_artist_spreads_albums`). On the owner's largest artist (155
    tracks, 23 albums), no album plays twice in a row.
  - One album by one artist: there is nothing to spread, so it is a uniform shuffle (133 of the
    owner's 136 albums with 8 or more tracks have a single track artist).
  - One artist holding more than half: the forced picks interleave the others as evenly as
    possible, and the remaining adjacent pairs are exactly the unavoidable ones. A 12-track album
    whose artist has 11 tracks always has 9.
- **Fairness:** spread must not bias *which* songs come early. Over 200 library shuffles, the share
  of each class of track in the first tenth was 10.0 % (artists with one song), 9.9 % (2–9 songs)
  and 10.0 % (10 or more songs). The ideal is 10 %.
- **Why dithering and not Fiedler's balanced shuffle:** both remove adjacent same-artist pairs in
  the library. Inside one artist, Fiedler's column merge clusters albums: 49 % of 10-track windows
  repeat an album against 13 %, and the closest repeat sits at 0.52 of the ideal distance against
  0.81. Numbers in §Measured.

### 3. Weighted by taste
- **Inputs:**
  - the entries;
  - a `Weight` per entry from the taste snapshot (§Weighted-shuffle inputs); weight 0 means never;
  - `first`, the seed.
- **Pseudocode:** Efraimidis–Spirakis as an exponential race, then the same no-adjacent pass:
  ```
  rng = Pcg64Mcg(seed, cycle)
  keyed = []
  for t in items:                                  # in context order, so the draws are reproducible
      u = 1 - next_f64(rng)                         # (0, 1]
      if w(t) > 0: keyed.push((-ln(u) / w(t), t))   # draw even for w = 0 (skipped), so the stream doesn't shift
  order = [t for (_, t) in sort(keyed)]            # ascending: heavier tracks tend to come first
  order = no_adjacent(order, artist)                # no same artist twice in a row (it moves almost nothing)
  if first: move it to the front (`first` plays even with weight 0: the user picked it)
  ```
- **Properties:**
  - P(a track is first) = `w / Σw` exactly.
  - The whole order has the distribution of drawing tracks one by one, in proportion to weight,
    without replacement.
  - It is **memoryless:** re-racing the unplayed tail keeps the distribution exact. That is what
    an edit in the middle of a pass uses (§Tracks added mid-play).
- **Complexity:** O(n log n).
- **Small sets:** if every weight is 0 (everything hated or excluded), the context plays **in order**, with a
  one-line notice (owner, Q3).
  Otherwise the same as pure random, with weights.
- **One-artist sets:** the no-adjacent pass is a no-op there (there is no other artist), so the
  order is the plain race.
- **Why it also spreads artists:** the owner's three algorithms are separate choices, but a
  weighted order of a library otherwise plays the same artist twice in a row about 30 times. The
  pass removes all of those and leaves the weighting intact: mean ranks per class are identical
  with and without it, to three decimals (§Measured). Q5 asks whether the owner wants that.

## Behaviour shared by all three

### Turning shuffle on
- **The playing track keeps playing.** It becomes `order[0]` and the rest of the context is
  shuffled after it.
  - This is Spotify's behaviour, and tuna's.
  - "The rest" is every other track of the context, including ones already heard in this context,
    because turning shuffle on means "shuffle this". Q4 asks about the alternative.
- **Nothing playing, and the user presses "Shuffle play" on a context:** the order starts at its
  own first entry.
- **The user taps a row with shuffle on:** that track plays first, and the rest of the context is
  shuffled after it.

### Turning shuffle off
- **Back to the context order:** the context position becomes the playing track's index in the
  context order, and playback continues with the next track in that order.
- **Excluded tracks play again in order.** The exclusion is "from shuffle", so ordered play keeps
  them.
- **The permutation and seed are dropped.** Turning shuffle on again draws a new seed.

### Changing the algorithm while playing
- The played prefix of the order stays as it was (history, and "previous", keep working).
- The unplayed rest is re-ordered with the new algorithm. The current track stays current.

### Skip and back
- **Next:** the first user-queue entry if there is one; otherwise `order[position + 1]`.
- **Previous:**
  - more than 3 s into a track restarts it;
  - otherwise it returns to the history's last entry: a context track sets the position back, and a
    user-queue track is played again from the history.
  - In the first track of pass `c > 0`, previous goes to the last track of pass `c − 1`, which is
    regenerated from `(seed, c − 1)`. Nothing has to be stored for it.
- **A skip is a small taste signal** (owner, Q7): weighted gives songs played through a mild boost and early
  skips a slight penalty (factor `P`, §Weighted-shuffle inputs). Skip and back themselves never reorder the pass.

### Repeat-all: a new permutation per pass (recommended)
- **Repeat-all with shuffle draws a new permutation for every pass**, from `(seed, cycle + 1)`.
  - Spotify, Winamp's "morph" and the owner's "make it feel random" all point there.
  - Replaying the same order is the "it plays the same sequence every time" complaint.
- **The boundary rule:** a naive new pass often replays a track that just played.
  - Measured on a 100-track playlist: in 97.9 % of pass boundaries, some track played within 25
    positions of its last play.
  - The rule: the first `g = min(⌊n/4⌋, 50)` places of the new pass may not hold any of the last
    `g` tracks of the old pass.
  - Each offender is swapped with a random track from the back half of the new pass that wasn't in
    the old tail. The swap uses the same generator, so it stays deterministic.
  - Measured: 0 % of boundaries replay within `g`, at every size tried (§Measured).
  - Spread and weighted run their no-adjacent pass again after the swap. This fixes the boundary
    too: pass `c + 1`'s first track must not share an artist with pass `c`'s last.
- **Repeat-one** has nothing to shuffle. **Repeat off:** the end of the order ends the context
  (radio can continue it later, M9).

### Tracks added and removed mid-play
- **Recommended context model: a snapshot taken when the context starts** (Q2).
  - Editing a playlist while it plays doesn't change what plays.
  - "Add to queue" goes to the user queue, which never touches the permutation.
- **If the owner picks live contexts instead (Q2), the rules are:**
  - **Pure random:** the new entry goes to a uniformly random slot in the unplayed part. This is
    MPD's rule, and it keeps the order exactly uniform.
  - **Spread:** the slot in the unplayed part farthest from that artist's nearest neighbours; ties
    are broken at random.
  - **Weighted:** re-race the unplayed part with the new entry. This is exact by the memoryless
    property; the UI says "upcoming order refreshed".
  - **Removed entries** leave the order; nothing else moves.
- **The library context** is still a snapshot; a scan that adds songs changes the next library
  shuffle.

### Exclusions in an explicit context
- **Recommended:** a shuffle-excluded song (song, album or artist level, scope `shuffle_radio`) is
  left out of **every** shuffle algorithm in **every** context, including a playlist or an album
  the user started on purpose.
  - It still plays when shuffle is off.
  - It still plays when the user taps it.
- **Why:** the flag says "exclude from shuffle", and it exists for songs that break a shuffle:
  intros, skits, hidden tracks, a 40-minute live jam, a seasonal song.
  - Inside a playlist it is still a shuffle, so the user's flag still applies.
  - The playlist's ordered experience is untouched.
  - The alternative, honouring the flag only in implicit contexts (library, artist, radio), would
    make it fail exactly where people shuffle most: their playlists.
- **Hated songs:** the owner put "hated never" under the weighted algorithm. Pure random and spread
  play them, unless the owner extends the rule (Q1).
- **Marking a song while its context plays:**
  - Excluding or hating a song that is already **upcoming** in the order makes the client also send
    a `Remove` for that entry.
  - Already played songs are done for this pass.
  - The domain stays pure: the shuffle never looks marks up while advancing.
- **Which artist an artist exclusion matches:** any artist credited on the track, so "feat." too.
  If you exclude an artist you don't want to hear them in a shuffle.

## Measured
Simulated in Python on the owner's real library metadata. A read-only copy of a scan database was
used: 2,729 tracks, 484 primary artists, 812 release groups. The largest artist has 155 tracks,
268 artists have exactly one, and the median release has 1 track.
- The scratch database holds no loves, ratings, exclusions or plays, so the **taste profile is
  synthetic and seeded**:
  - 6 % of tracks loved, 2 % hated;
  - 15 % rated (1–5 stars, weighted toward 3–4);
  - exclusions by shape: every track under 45 s (11 intros and skits) and one 10-track artist;
  - 400 plays over 30 days, 70 % from 40 favourite artists.
- The scripts were throwaway; `chorusd shuffle-metrics` (G-156, session 017) is their permanent
  form, over a real database with the Rust shufflers (§The metrics command).
- Unless stated otherwise, each row averages 100–200 seeded runs.
- **Columns:**
  - **adj:** adjacent same-key pairs, as mean / worst.
  - **run:** the longest same-key run, as mean / worst.
  - **gap ratio:** per key with 2 or more tracks, the closest repeat ÷ the ideal distance `n/k`,
    averaged; 1.0 is perfect.
  - **10-windows:** the share of 10-track windows holding a repeated key.

### Spread against random (artist key, unless the row says album)
| Context | Algorithm | adj | run | gap ratio | 10-windows | ms (Python) |
|---|---|---|---|---|---|---|
| Library, 2,729 (expected adj under uniform: 30.5) | random | 30.3 / 45 | 2.60 / 4 | 0.30 | 38.0 % | 8 |
| | spread (dither + greedy) | **0.0 / 0** | 1.00 / 1 | **0.90** | **0.1 %** | 47 |
| | Fiedler (for comparison) | 0.0 / 0 | 1.00 / 1 | 0.89 | 3.6 % | 16 |
| Library, album key (expected 10.6) | random | 10.7 / 21 | 2.08 / 4 | 0.27 | 15.8 % | |
| | spread | 0.4 / 4 | 1.35 / 2 | 0.80 | 0.7 % | |
| | Fiedler | 0.4 / 3 | 1.32 / 2 | 0.73 | 0.6 % | |
| Largest artist, 155 tracks, album key (expected 8.6) | random | 8.9 / 17 | 2.48 / 5 | 0.19 | 95.5 % | 0.6 |
| | spread | **0.0 / 0** | 1.00 / 1 | **0.81** | **13.4 %** | 1 |
| | Fiedler | 0.0 / 0 | 1.00 / 1 | 0.52 | 49.4 % | 0.9 |
| 100 tracks sampled from the library (expected 0.6) | random | 0.5 / 3 | 1.38 / 2 | 0.59 | 23.0 % | 0.5 |
| | spread | 0.0 / 0 | 1.00 / 1 | 0.97 | 0.0 % | 1 |
| Three artists, 10 + 10 + 4 (expected 8.0) | random | 8.1 / 14 | 3.58 / 8 | 0.39 | — | 0.1 |
| | dither alone | 0.5 / 5 | 1.21 / 2 | 0.81 | — | 0.2 |
| | spread (dither + greedy) | **0.0 / 0** | 1.00 / 1 | 0.85 | — | 0.2 |
| One 12-track album, 11 + 1 by artist (unavoidable: 9) | every algorithm | 9.1 / 10 (greedy: 9) | | | | |

The album-key adjacency left in the library (0.4) comes from compilations: tracks of one album by
different artists. The artist pass can't see them, and they are rare.

- **Property check of the greedy pass:** 30,000 random groupings (1–60 tracks, 1–60 artists,
  3 albums each).
  - Dither + greedy reached the unavoidable minimum in all 30,000.
  - Dither + forward swap repair missed it in 1,174 (by 1 to 7 pairs).
  - Dither + swap repair in both directions missed it in 1,062.

### Pure random: uniformity
Per-row multinomial chi-square tests (each position's track counts, or each track's position
counts). Their p-values should be uniform on [0, 1].
| Set | Shuffles | Rows with p < 0.05 | KS distance of the p-values (5 % critical) |
|---|---|---|---|
| n = 2 | 100,000 | 0 of 2 | 0.94 (0.96) |
| n = 3 | 100,000 | 0 of 3 | 0.41 (0.79) |
| n = 10 | 100,000 | 3 of 10, then 1, 1, 0, 1, 0 in five more seeds | 0.28 (0.43) |
| n = 50 | 20,000 | 2 of 50 (4 %) | 0.12 (0.19) |
| Library, each track's position decile | 2,000 | 5.6 % of 2,729 | 0.022 (0.026) |

No test rejects uniformity. The 3-of-10 in the first n = 10 seed is chance: five further seeds gave
0–1 of 10. (A naive single chi-square over the whole n × n table is the wrong test: rows and
columns are constrained, so its expectation is `n(n−1)`, not `(n−1)²`. An early run fooled us that
way.)

### Weighted: fairness, the "never" cases, recency
Synthetic taste as above; `TAU = 7 days` (the recommended value) unless the row says otherwise.
- **Never:** 74 tracks have weight 0 (54 hated, 20 excluded). Across 200 library shuffles they
  appeared 0 times. 0 of 200,000 first picks on a 100-track sample were weight 0.
- **Fairness of the first pick** (100-track sample, 200,000 shuffles, `TAU = 3`): chi-square 118.9,
  98 degrees of freedom, p ≈ 0.07, so observed matches `w/Σw`. By class, expected → observed:

  | Class | Expected | Observed |
  |---|---|---|
  | loved | 23.69 % | 23.49 % |
  | 4–5 stars | 9.95 % | 10.11 % |
  | played in the last 3 days | 0.38 % | 0.38 % |
  | other | 65.99 % | 66.02 % |
  | never | 0 % | 0 % |
- **Where classes land** (mean normalised rank in a library order; 0 = first, 0.5 = middle):

  | Class | Rank |
  |---|---|
  | loved | 0.280 |
  | 4–5 stars | 0.375 |
  | other | 0.522 |
  | played in the last 3 days | 0.818 |

  The no-adjacent pass changes none of these at three decimals. It removes the weighted order's
  30.2 adjacent same-artist pairs (worst 55) down to 0.
- **Recently played avoidance:** how many of the first 100 tracks were played in the last 3 / 7
  days (library shares 1.0 % / 2.9 %, so uniform gives about 1 / 2.9):

  | Order | < 3 days | < 7 days |
  |---|---|---|
  | random | 0.99 | 2.73 |
  | spread | 1.03 | 2.87 |
  | weighted, `TAU` 3 d, floor 0.05 | 0.47 | 1.94 |
  | **weighted, `TAU` 7 d, floor 0.05 (recommended)** | **0.27** | **1.24** |
  | weighted, `TAU` 14 d, floor 0.02 | 0.16 | 0.78 |
  | weighted, `TAU` 30 d, floor 0.02 | 0.10 | 0.44 |
  | best of 8 random orders (Spotify 2025 style) | 0.29 | 1.01 |
  | best of 32 random orders | 0.16 | 0.57 |

  Weighted with `TAU = 7` matches Spotify-style best-of-8 at one eighth of the work, and it says
  why each track is where it is.

### Repeat-all boundary
How close a track comes to its own last play across a pass boundary:
| Pass length | `g` | Min replay distance, naive → with the rule | Boundaries replaying within `g`, naive → with the rule |
|---|---|---|---|
| 12 | 3 | 3.8 → 5.6 | 45.1 % → **0 %** |
| 20 | 5 | 5.1 → 8.4 | 59.3 % → **0 %** |
| 100 | 25 | 12.0 → 32.9 | 97.9 % → **0 %** |
| 2,729 | 50 | 66.5 → 96.4 | 33.0 % → **0 %** |

## Tests
Unit and property tests in `chorus-domain::shuffle` and `chorus-domain::queue`. They are
deterministic: every statistical test uses fixed seeds and thresholds with wide margins, so they
can't flake. Run with `capped.sh cargo test -p chorus-domain`.

**Shuffle (`chorus-domain/src/shuffle.rs`):**
| Test | Kind | Checks |
|---|---|---|
| `seeded_orders_are_reproducible` | unit, golden vector | seed 42 over 10 items gives a fixed array for each algorithm; fails if the generator or the code changes the stream |
| `every_algorithm_is_a_permutation` | proptest | any n ≤ 300, groups, weights > 0, seed: output = input as a multiset, each entry once |
| `zero_weight_never_appears` | proptest | weighted output = the input minus the weight-0 entries, unless one is `first` |
| `first_comes_first` | proptest | with `first`, `order[0] == first` for every algorithm |
| `small_sets` | unit | n = 0, 1, 2 for every algorithm; n = 2 gives both orders across seeds |
| `pure_random_positions_are_uniform` | statistical, seeded | n = 10, 100,000 shuffles, per-position chi-square; no row below p = 0.001 |
| `spread_reaches_the_unavoidable_minimum` | proptest | adjacent same-artist pairs == `max(0, 2·k_max − n − 1)` for any grouping (the property the Python check ran 30,000 times) |
| `spread_one_artist_spreads_albums` | unit | one artist with 3 albums: no two adjacent tracks from one album when avoidable |
| `spread_keeps_each_track_equally_likely_early` | statistical, seeded | on the library-shaped fixture, each size class's share of the first tenth is within 10 % ± 1 |
| `spread_beats_random_on_the_fixture` | statistical, seeded | fixture: the owner's library *shape* (artist and album size histogram, no names); adj = 0, gap ratio ≥ 0.85, 10-windows ≤ 1 % |
| `weighted_first_pick_follows_weights` | statistical, seeded | 50 items, 200,000 races, chi-square against `w/Σw`, p > 0.001 |
| `weighted_equal_weights_is_uniform` | statistical, seeded | all weights 1: the same per-position test as pure random |
| `weighted_classes_rank_in_order` | statistical, seeded | mean rank loved < rated 4–5 < other < played in the last 3 days |
| `weighted_no_adjacent_keeps_ranks` | statistical, seeded | mean class ranks with and without the pass differ by < 0.01 |
| `weight_formula` | unit | the table in §Weighted-shuffle inputs: hated → 0, excluded → 0, loved ×3, 5★ ×2.5, inherited album 5★ ×√2.5, age 0 → floor, age ≫ TAU → 1 |
| `weight_rejects_nan_and_negatives` | unit | `Weight::new(f32::NAN)`, `-1.0`, infinity → error |
| `new_pass_new_order` | unit | pass 0 ≠ pass 1 for n ≥ 4 |
| `pass_boundary_keeps_the_tail_out_of_the_head` | proptest | no track of pass c's last `g` is in pass c+1's first `g`; no same artist across the seam for spread and weighted |
| `previous_pass_is_regenerated` | unit | from pass 1's first track, previous gives pass 0's last |

**Queue (`chorus-domain/src/queue.rs`, extending the existing tests):**
| Test | Checks |
|---|---|
| `user_queue_plays_before_the_context` | Append, then Advance: the user entry plays, then the context continues where it was |
| `play_next_goes_to_the_front_add_to_the_end` | two PlayNext and an Append give the owner's order |
| `a_new_context_replaces_the_user_queue_too` | PlayContext empties the user queue |
| `user_queue_is_never_shuffled` | SetShuffle on/off and every algorithm leave the user queue untouched |
| `shuffle_on_keeps_the_current_track_first` | order[0] is the playing entry |
| `shuffle_off_restores_the_context_order` | after any number of advances, off continues at context index + 1 |
| `advance_is_conditional` | an `Advance` naming a stale "now" is refused, so two devices can't double-skip |
| `jump_into_the_user_queue_drops_the_entries_before_it` | Spotify's rule |
| `invariants_survive_any_edit_sequence` | the existing proptest with the new ops (PlayContext, SetShuffle, Advance, Previous, ClearUserQueue) and the new invariants (§Data model) |
| `a_v1_queue_reads_as_one_context` | the flat JSON of today's queue loads as a context of the same tracks, nothing lost |
| `subsonic_flatten_round_trip` (chorus-subsonic) | getPlayQueue → savePlayQueue of the same list changes only the position |

**Real data:** G-156's dev command prints this document's tables from a real database. The owner
runs it on a real library when tuning the constants. It is read-only.

## The two-layer queue

### Data model (the server's queue document, one JSON row as today)
```rust
pub struct Queue {
    version: QueueVersion,
    next_id: u64,                       // entry ids: unique and never reused, across both layers
    repeat: Repeat,
    shuffle: Option<Algorithm>,         // the user's preference; it survives a new context (Spotify)
    now: Option<Now>,                   // what plays: a context slot or a user-queue entry
    user: Vec<Entry>,                   // "Next in queue": Play next = front, Add to queue = end; ≤ 1,000
    context: Option<Context>,
    history: VecDeque<Played>,          // the last 100 played: previous, and the queue view's "recently played"
}
pub enum Now { Context { slot: u32 }, User { entry: Entry } }   // a user entry leaves `user` when it starts
pub struct Context {
    source: ContextRef,                 // what was started (for "Next from: <name>", and Subsonic)
    entries: Vec<Entry>,                // the context order, a snapshot; ≤ 10,000
    order: Option<ShuffleOrder>,        // None = play in context order
    position: u32,                      // index into the play order of the last context track started
}
pub struct ShuffleOrder { algorithm: Algorithm, seed: Seed, cycle: u32, slots: Vec<u32> }  // slots index `entries`
pub enum ContextRef {                   // wire_enum-style tagged union
    Album(ReleaseUid), Playlist(PlaylistUid), Artist(ArtistUid), Search { query: String },
    Library, Liked, Tracks /* an ad-hoc list: today's Replace, a Subsonic save */,
}
pub struct Played { entry: Entry, from: Layer }
```
- **Invariants,** held by private fields, `apply` and `validate` on read-back, like today:
  - entry ids are unique across `user`, `context.entries`, `now` and `history`, and below
    `next_id`;
  - `order.slots` is a permutation of a subset of `0..entries.len()`, the subset being every slot
    except the excluded ones. A slot appears at most once, and only below `entries.len()`.
  - `position < play order length`;
  - `Now::Context { slot }` names a slot that exists;
  - `user.len() ≤ 1,000`, `entries.len() ≤ 10,000`, `history.len() ≤ 100`;
  - the version grows by exactly 1 per successful edit; a failed edit changes nothing.
- **Size:** a 10,000-entry shuffled context is about 300 KB (entries) + 50 KB (slots). That is the
  same order as today's limit, for an edit made at human speed.

### QueueOp changes
| Op | Effect | Today |
|---|---|---|
| `PlayContext { source, tracks, start: Option<usize>, seed }` | replaces the context and empties the user queue. With shuffle on, `seed` shuffles it and `start` (if any) plays first; with shuffle off, play from `start` (or 0) | replaces `Replace` (kept one release as `PlayContext{source: Tracks}`) |
| `PlayNext { tracks }` | front of the **user queue** | was "after the current entry" |
| `Append { tracks }` | end of the **user queue** | was "end of the queue" |
| `Remove { entries }` | from either layer; removing a context entry drops its slot from the order | same |
| `Move { entry, before }` | within the user queue; moving a context entry into the user queue **promotes** it (Spotify's drag into the queue). Context order can't be edited (it is the album's or playlist's) | same op, narrower |
| `Arrange { entries, beside, after }` | entries still to come go right before or after another one, in either layer and from one to the other (owner, 2026-12-16: the queue is reordered by dragging). The context's snapshot or its shuffled order changes, never the album or playlist itself | added |
| `Jump { entry }` | a context entry: the position moves there. A user-queue entry: it plays now, and the user entries before it are dropped (Spotify) | same op, two layers |
| `Advance { from: Option<EntryId> }` | the player finished or skipped: the next user entry, else the next context slot, else repeat (new pass) or stop. **Conditional:** refused (`QueueError::NotCurrent`) if `now` isn't `from`, so a replayed or doubled advance can't skip twice | new; the player used `Jump` |
| `Previous { from: Option<EntryId> }` | §Skip and back; conditional like `Advance` | new |
| `SetShuffle { shuffle: Option<Algorithm>, seed }` | on, off, or another algorithm (§Behaviour shared by all three) | new |
| `ClearUserQueue` / `Clear` | empty the user queue / both layers and the history | `Clear` existed |
| `SetRepeat { repeat }` | same | same |

- **The weights are not in the op.** The server computes them when it applies `PlayContext` or
  `SetShuffle` with `Weighted`, from its own marks and listens (§Weighted-shuffle inputs). An op
  stays small, and the server is the authority on taste.
- **client-core, replaying offline:** it computes the same order from its mirror (the same marks
  are mirrored, owner's session 007 rule) for the provisional queue. The server's answer replaces
  it.

### Connect: sync semantics and conflicts
- **Unchanged transport:** `POST /api/queue {expect, op}`, 409 with the current queue on a stale
  version, `Change::Queue` in the sync log, the live hub for transport state.
- **Concurrent edits commute where users expect them to:**
  - **Device A starts an album while B adds a song to the queue.** Whichever
    lands second is replayed on the first: a song added after the album stays, one added before it
    goes with the old queue.
  - **Two devices advance at once** (a race between the player's natural end and a remote "next").
    The second `Advance { from }` names a "now" that is gone, so it is refused and dropped. No
    double skip. Today's `Jump` had the same property by accident; now it is explicit.
  - **Two `SetShuffle`s:** last writer wins. Both carry seeds, so each device's provisional order
    is replaced by the server's.
  - **`SetShuffle` replayed on top of someone's new context** (an offline toggle, then the phone
    started an album): shuffle is a preference, so the replay shuffles the new context. That is
    what "I turned shuffle on" means.
- **The played prefix is history,** so an edit never reorders the past.
- **Offline replay** (client-core `queue_sync`, unchanged in shape): intents carry their seeds. A
  replay on the server's newer queue gives the server's order, and the remap of entry ids already
  handles new ids. `Advance` and `Previous` intents that no longer fit are dropped and reported,
  like a stale `Remove` today.
- **Persisting pending intents** (G-009): built in session 017 (the mirror's `queue_pending`),
  so a crash no longer loses a shuffle toggle.

### Subsonic play queue (savePlayQueue / getPlayQueue)
**Built (session 017, G-153):** `chorus-subsonic/src/queue.rs` (`plan` is the pure mapping below, unit-tested as `subsonic_flatten_round_trip` and two more). The mapping:
- **getPlayQueue** flattens the two layers into Subsonic's one list:
  `context tracks already played (in play order) + now + user queue + rest of the context (in play order)`.
  - `current` = the now track's id; `position` = the saved position in milliseconds.
  - With the OpenSubsonic `indexBasedQueue` extension, `getPlayQueueByIndex` returns
    `currentIndex` = the length of the played part. This resolves a song queued twice.
- **savePlayQueue:**
  - **The list equals the flattened queue** (by id, or by index with the extension): only `now` and
    the position change. Symfonium-style clients save the queue every few seconds just to save the
    position, and this must not flatten the two layers.
  - **The list differs:** it becomes `PlayContext { source: Tracks, tracks: <the list>, start:
    <current index> }` with shuffle **off**: the client shuffled it itself, so the given order *is*
    the order. The user queue is emptied, because its tracks are in the list.
- **What Subsonic loses:**
  - the layer split ("Next in queue" against "Next from");
  - the context's identity and name;
  - the shuffle algorithm, seed and un-shuffle (the context order);
  - repeat;
  - the history;
  - entry ids (duplicates resolved by position only with the index extension).
  
  Shown in SUBSONIC.md when built.

### Migration from today's flat queue
Today's row is `{version, entries, current, repeat, next_id}`. It is read as:
- one context, `source: Tracks`, with the same entries, unshuffled;
- `position` and `now` = the current entry's index;
- an empty user queue and history;
- the same `version` and `next_id`, so entry ids stay valid.

The read path accepts both shapes (a `serde(untagged)` pair, or a `"v": 2` field). Writes are always
v2. The schema still changes freely until the first deploy, but the conversion is about 20 lines,
and it keeps whatever is queued on the owner's devices. The DTO changes with the domain type:
`chorus-wire::queue::QueueDto` gains `user`, `context`, `now`, `history` and `shuffle`, and loses the
flat `entries`. Then OpenAPI is re-blessed and the TypeScript client regenerated.

### UI
**TUI (Queue view, `2`):**
```
  Now playing
  ▶ Song title — Artist · Album                                  3:12
  Next in queue                                             (3)  J/K move · x remove
    Song queued with "a" (play next)
    Song queued with "e"
    …
  Next from: Album name   ⇄ spread                          (41)
    Song in play order
    …
  Recently played                                     (collapsed, Enter opens)
```
- **Keys:**
  - `r` toggles shuffle with the last algorithm (default: spread, Q6);
  - *(superseded 2026-12-11: `R` stays repeat; the algorithm is a Settings option, G-224)* `R` opens a three-line picker (random / spread / weighted, each with one line saying what it
    does);
  - `x` on a "Next from" row removes that entry for this play;
  - `a`/`e` on any row keep their meaning (play next / add to queue → the user queue).
- **Player bar:** the shuffle state shows as `⇄ spread` next to the repeat state. Today there is
  no indicator; the owner asked for none until this design.
- **The footer hint** for the Queue view becomes `Enter play · x remove · J move · r shuffle`.
- **Web:**
  - The transport keeps `⇄` (DESIGN-UI.md rule 10: transport is never hidden). A click toggles
    shuffle; a long press or the caret opens the same three choices with their one-line
    descriptions.
  - The queue panel has the same three headings: "Next in queue", "Next from: <context>", and the
    history above.
  - A weighted order can show each track's *why* on hover ("loved", "played 2 days ago"),
    DESIGN-UI.md innovation 7.

## Weighted-shuffle inputs
### The formula
For user `u` and track `t` (recording `r`, release group `g`, credited artists `A`):
```
w(t) = 0                                   if hated(u, r)
                                           or excluded(u, shuffle_radio, r | g | main artist of t)
     = min(W_MAX, L · S · R · P)           otherwise
L = W_LOVE                                 if loved(u, r)
  = sqrt(W_LOVE)                           else if starred(u, g) or starred(u, primary artist)
  = 1
S = W_RATING[stars(u, r)]                  if the recording is rated
  = sqrt(W_RATING[stars(u, g)])            else if the album is rated
  = sqrt(W_RATING[stars(u, primary artist)]) else if the artist is rated
  = 1
R = 1 − (1 − R_FLOOR) · exp(−age / TAU)    age = now − the user's last counted listen of r; R = 1 if never
P = min(P_MAX, 1 + P_DONE · ln(1 + done)) · max(P_MIN, P_SKIP ^ skips)
                                           done  = the user's plays of r heard to the end in the last P_WINDOW
                                           skips = plays of r skipped before P_EARLY in the last P_WINDOW
```
- **Skips and completions (owner, 2026-12-11):** "a small signal, mostly positive". Played-through songs get a
  logarithmic boost capped at `P_MAX`; early skips cost a little each, floored at `P_MIN`, so a song skipped
  because it didn't fit the moment is never buried. Both counts come from play events (not counted listens).
- **Exclusion matches the MAIN artist only** (owner, Q10): an excluded artist's own songs never shuffle; songs
  where they only feature still do.
- **Inherited signals** (an album or artist star, or rating) count at **square-root strength.** A
  5-star album lifts its songs ×1.58, not ×2.5, and the song's own rating wins when there is one.
- **"Recently played" uses counted listens** (`listen` linked to the recording through
  `listen_link`), not raw play events: a skip after 5 s is not "heard recently".
- **"now" is the server's clock** when the order is computed (the snapshot). The order doesn't
  drift during a pass.

### Constants (named in `chorus-domain::shuffle`, tuned by measurement, not user settings)
| Constant | Value | Why |
|---|---|---|
| `W_LOVE` | 3.0 | loved songs about 3× likelier at every draw; measured mean rank 0.28 against 0.52 |
| `W_RATING` | 1★ 0.25 · 2★ 0.5 · 3★ 1.0 · 4★ 1.6 · 5★ 2.5 | 3★ is neutral; symmetric on a log scale around it, with 5★ a little under a love |
| `R_FLOOR` | 0.05 | a song played a minute ago is 20× less likely, never impossible (impossible is the exclusion flag's job) |
| `TAU` | 7 days | measured: among the first 100 of a library shuffle, plays from the last 3 days fall from 0.99 to 0.27 and from the last 7 days from 2.73 to 1.24; 3 days was too weak (0.47 / 1.94), 14+ days starts to bury a week's favourites |
| `P_DONE` | 0.15 | played to the end: 1 play ×1.10, 5 plays ×1.27, 20 plays ×1.46 (to measure on the owner's data) |
| `P_MAX` | 1.5 | completions alone never outweigh a rating step |
| `P_SKIP` | 0.95 | each early skip −5 % |
| `P_MIN` | 0.8 | skips alone never cost more than −20 % |
| `P_EARLY` | 30 s | a skip after 30 s is a change of mood, not a verdict |
| `P_WINDOW` | 90 days | old habits fade |
| `W_MAX` | 10.0 | a cap so no single song dominates, if constants are tuned up later (today's maximum is 3 × 2.5 = 7.5) |

### The "never" cases and an explicit context
- **Hated or excluded (song, album, or the song's main artist):** weight 0, left out of a weighted order in every context.
  Excluded is also left out by pure random and spread (§Exclusions in an explicit context).
- **The user taps a weight-0 song:** it plays, as `first`. An explicit pick beats a shuffle rule;
  the rest of the context is still weighted.
- **Shuffling a playlist that contains an excluded song** (the owner's example): the song is
  skipped in shuffle and plays in order. Why, in one line: the flag is "exclude from shuffle", and
  a playlist on shuffle is a shuffle.
- **Every track has weight 0:** the context plays in order with a one-line notice ("everything here is excluded
  from shuffle: playing in order") (owner, Q3).

## Owner's answers (2026-12-11)
The eleven questions of the first draft, answered. Where the answer differs from the draft's recommendation,
the body above has been changed to match.

1. **Hated songs in pure random and spread:** no — **only weighted skips hated songs** (as recommended).
2. **Snapshot or live contexts:** **snapshot** at start (as recommended).
3. **A shuffle that leaves nothing** (every track excluded, or hated under weighted): **play the context anyway,
   IN ORDER, with a one-line notice.** (Differs from the draft, which played it in the chosen algorithm.)
4. **Shuffle on mid-context:** **shuffle everything else** (as recommended).
5. **Same artist twice in a row:** **weighted avoids it too** (the no-adjacent pass); pure random stays uniform.
6. **Default algorithm:** **spread** (as recommended), remembered per user.
7. **Skips as a taste signal:** **yes, a small one, mostly positive**: songs played through get a boost, early
   skips a slight penalty (factor `P`). (Differs from the draft's "not now".)
8. **Recency per artist:** not asked again; the draft's default stands (no; spread keeps artists apart).
9. **Repeat-all:** **a new order every pass**, with the boundary rule (as recommended).
10. **Artist exclusion and featured credits:** **the MAIN artist only**; songs where the artist only features
    still play. (Differs from the draft's "any credited artist".)
11. **Household mode:** **none**; weights are always the queue owner's.

## Registered gaps [G-015]
| Id | What |
|---|---|
| G-015 | Shuffle as a whole: designed here (session 012); the build is the rows below |
| G-113 | The two-layer queue (context + user queue), the new QueueOps and the v1 → v2 read path |
| G-150 | `chorus-domain::shuffle`: the three algorithms, `Weight`, the generator and the golden vector, the no-adjacent pass, the repeat-all boundary rule, and their tests |
| G-151 | The queue's shuffle state end to end: `SetShuffle`, `PlayContext`, `Advance`/`Previous`, stored permutation and seed, the wire DTO, OpenAPI, client-core's player and `queue_sync` |
| G-152 | The taste snapshot service: weights from loves, hates, stars, ratings (with inheritance), exclusions (song, album, main artist), play-through and early-skip counts and last counted listens, on the server and from the client mirror |
| G-153 | Subsonic `getPlayQueue`/`savePlayQueue` and the OpenSubsonic `indexBasedQueue` extension, with the flattening of §Subsonic |
| G-154 | TUI: the Queue view's three sections, `r`/`R`, the player-bar indicator, removing upcoming context rows |
| G-155 | Web: the ⇄ menu with the three algorithms, the queue panel's headings, the per-track *why* for weighted |
| G-156 | A read-only `chorusd` dev command that prints this document's metrics for a real database (the Python simulation made permanent) |

_Written in session-012 — 2026-12-11 (shuffle design)._
_Updated in session-013 — 2026-12-11 (the owner's answers written in: skip/completion factor P, main-artist exclusion, all-excluded plays in order)._
_Updated in session-013 — 2026-12-11 (G-150 built: chorus-domain::shuffle)._
_Updated in session-013 — 2026-12-11 (the two-layer queue built in chorus-domain; what is left)._

## Owner requests after trying the TUI (2026-12-11)
- **Controls** [G-224]: `r` turns shuffle on and off (it cycled the algorithms); the algorithm
  is a per-user setting in Settings; "shuffle the whole library" is a context, played lazily
  rather than as one 100k-entry list.
  **Built (session 013):** the setting `shuffle_algorithm` (domain `UserSettings`, store
  `user_setting` row, wire DTO/patch, `PATCH /api/me/settings`, synced as `Change::Settings`);
  client-core `account_settings::{set_shuffle_algorithm, step_algorithm, algorithm_label}` and
  `playing::{toggle_shuffle, shuffle_all}`; the TUI's "Shuffle with" row, `r` toggle and `g r`.
  `Algorithm::cycle` was removed. **Still open:** the library context is sent eagerly — one
  track per song, sampled down to `MAX_ENTRIES` (10 000) by the seed when the library is larger
  — instead of played lazily from the server's library; the web and Subsonic don't have the
  controls yet (G-155, G-153).

_Updated in session-013 — 2026-12-11 (owner requests after trying the TUI)._
_Updated in session-013 — 2026-12-11 (G-224 controls built; the lazy library context still open)._

## Random mixes (G-246, session 016)

Subsonic's `getRandomSongs` and the native `GET /api/library/random-tracks` reuse the shufflers
instead of `ORDER BY random()` (owner, 2026-12-11: "your shuffler"):

- **Candidates:** `Store::mix_candidates`, one query over the library. It takes tracks that are
  playable here (a present local copy), not hidden, within the asked years, and not hidden from
  shuffle by the user. It reads their taste with the same SQL columns the queue's facts read
  (`taste_columns!`, `taste_at`), so the two can't drift.
- **Order:** `shuffle::mix` runs the user's algorithm (Settings) as pass 0 with no first track,
  then takes the first `size`.
  - Spread gives artist variety across the mix.
  - Weighted never picks a hated song. When every candidate is hated it answers nothing, because a
    mix has no "in order" to fall back to.
- **Seed:** drawn fresh per call and answered by the native route, so a client can repeat a mix
  while the library is unchanged. Subsonic has no seed.
- **Cost:** the whole library is shuffled to take `size`. On a copy of the owner's library the
  candidates query took **41 ms** for 2,729 tracks (sqlite3, three runs, 2026-12-11). A library of hundreds of thousands would want a sampled candidate set first; the
  sample should be taken before the shuffle, so spread still applies.
- **Genre:** the candidates are only the songs of that genre, by the fallback of [GENRES](GENRES.md). A genre the library lacks answers no songs.

_Updated in session-016 — 2026-12-11 (random mixes)._
_Updated in session-017 — 2026-12-12 (Subsonic play queue built: G-153)._

## The Queue view's sections, as built (session 017) [G-154]
client-core `queue_view::rows(&Queue)` cuts the flat view (`Queue::entries`) into sections in
its own order: **Played** (this pass's context tracks before the current one, dimmed), **Now
playing**, **Next in queue (n)** (the user queue) and **Next from: <name> · ⇄ <algorithm> (n)**.
Each entry row keeps its flat index, so the edits that take one (`move_one`) are unchanged.
`context_label` names the context from the mirror (album, playlist, artist; "your library",
"liked songs", "a mix", else "the list"). "Recently played" as a collapsed history section is
not built: the Played section covers this pass, and the history list (the last 100) has no
reader yet. The TUI selects over these rows and never lands on a heading (`page::step_selectable`,
shared with the album and song pages); after an edit the selection stays on its entry.

_Updated in session-017 — 2026-12-12 (G-154: the Queue view's sections)._

## The player advances (session 017) [G-151]
client-core's player moves on with `QueueOp::Advance { from }` when a track completes, on Next
and on a gapless hand-over (`advance_from`), and then plays what the queue made current. So the
user queue's front plays first and a repeat-all wrap draws the next pass's order (the boundary
rule) instead of jumping back to the old first entry. Choices made (overnight, no owner input):
- **At the end** (repeat off, nothing after) no edit is sent: the last track stays current, so
  Play starts it again, as before. (`Advance` there would leave nothing current.)
- **Repeat one** replays the track without an edit.
- **A refused advance** (`from` is no longer current, e.g. an edit from another device crossed
  it) falls back to the flat view's next entry, made current by a `Jump`.
- **Gapless:** the preload is still the flat view's next entry; if the queue's advance picks
  another (a reshuffled new pass), what already plays is made current by a `Jump`.
- **Previous** keeps the flat rule (restart after 3 s, else the entry before in the flat view);
  the queue's history-based `Previous` is not used yet.
- **Known effect, connected:** the server applies the advance with real facts, client-core with
  none (G-152's client half). At a shuffled repeat-all wrap the two may pick different first
  tracks. The player then follows the server's answer (`rebased`), usually before the
  client's pick has loaded, since resolving its stream asks the server too. The gapless path
  is not affected: it `Jump`s to what already plays.
Test: `player::tests::a_repeat_all_wrap_draws_the_next_shuffled_pass`.

_Updated in session-017 — 2026-12-12 (G-151: the player advances)._

## Recency and play-through, as built (session 017) [G-152]
`chorus_domain::shuffle::Taste` gained `heard_ago_ms`, `done` and `skips`, and `weight()` is now
the whole `L · S · R · P` with the constants of the table above (`R_FLOOR`, `TAU_MS`, `P_DONE`,
`P_MAX`, `P_SKIP`, `P_MIN`, `P_EARLY_MS`, `P_WINDOW_MS`). The store's `taste_columns!` reads them
in the same query as the marks, for the queue's facts and the random mixes alike:
- the last counted listen: `MAX(listen.listened_at)` over the user's listens linked to the
  recording (`listen_link`), so a skip after 5 s is not "heard recently";
- `done`: the user's `play` rows of the recording ended `completed` since `now − P_WINDOW_MS`;
- `skips`: rows ended `skipped` with `heard_ms < P_EARLY_MS` in the same window.
The window and the early bound are bound from the domain's constants (`TasteBinds`), so the SQL
holds no copy of them. A listen stamped after the server's now counts as just heard. Test:
`queue::tests::play_statistics_reach_the_weights` (3 completions and 1 early skip this week, one
completion a year old left out; a listen a minute ago brings the weight under 0.1).
**Not measured yet:** the query's cost with the owner's listens (the copy used for the 41 ms
figure was deleted; a fresh scan has no listens). The three sub-selects use `play_by_recording`
and `listen_link_by_recording`.

_Updated in session-017 — 2026-12-12 (G-152: R and P built)._

## The metrics command (session 017) [G-156]
`chorusd --db <db> shuffle-metrics --user <name> [--runs 100] [--seed 1]` is read-only. It shuffles
the user's mix candidates: playable, not hidden, not excluded from shuffle, with the user's taste
as weights. Each algorithm runs `runs` times from consecutive seeds, and the output is §Measured's
columns per key: adjacent (mean / worst), the longest run (mean / worst), the gap ratio, the share
of 10-track windows with a repeat, and ms per order. The measures are pure functions in
`chorus_domain::shuffle::metrics` (unit-tested).

**First run** (2026-12-12): a fresh scan of the owner's `~/Music` (2,729 tracks, 484 main artists,
812 albums), no taste (so weighted orders are spread-like races of equal weights), 100 orders per
algorithm, release build:

| algorithm | key | adjacent | run | gap | 10-windows | ms/order |
|---|---|---|---|---|---|---|
| random | artist | 30.3 / 43 | 2.50 / 4 | 0.30 | 38.2 % | 0.09 |
| random | album | 10.7 / 19 | 2.13 / 4 | 0.27 | 15.8 % | 0.09 |
| spread | artist | 0.0 / 0 | 1.00 / 1 | 0.90 | 0.1 % | 2.97 |
| spread | album | 0.4 / 2 | 1.33 / 2 | 0.80 | 0.6 % | 2.97 |
| weighted | artist | 0.0 / 0 | 1.00 / 1 | 0.30 | 38.0 % | 2.16 |
| weighted | album | 0.4 / 2 | 1.30 / 2 | 0.27 | 15.6 % | 2.16 |

These match the Python simulation above to the first decimal (random 30.3 adjacent and 38 % of
windows; spread 0.0 adjacent, gap 0.90 and 0.1 % of windows; album key 0.4 adjacent). The Rust
shufflers behave as designed on real data. Weighted keeps artists from playing back to back (the
no-adjacent pass) but doesn't spread them otherwise, as designed. The scratch database was
deleted after the run.

_Updated in session-017 — 2026-12-12 (G-156: the metrics command and its first run)._
_Updated after session-017 — 2026-12-12 (the genre filter)._
