# Search: an exact, importance-ranked in-memory index

Search ranks every match by **text match and importance** together, exactly (no cap, no
sampling), within the §3.5 target of 10 ms at 100k tracks.

| Where | What |
|---|---|
| `crates/chorus-search` | The index and the ranking model. Pure: no I/O, no async. |
| `chorus-store` `search.rs` | `search_library()` reads the documents; `library_generation()` reports whether the library has moved. |
| `chorus-services` `search.rs` | `Search`: holds the live snapshot, keeps it current, and turns ids into rows. |
| adapters | `/api/search` and Subsonic `search3` both call `Search`. |

## Why not SQLite FTS5 (what chorus used until 2026-12-08)

- **Ranking cost.** FTS5's `bm25()` is an auxiliary function, called once per matching row.
  Ranking every match of a common prefix at 100k tracks took about 40 ms for `the` and 45 ms for
  `th` (34 % of the owner's tracks match `th`). That breaks the 30 ms p99 budget. Unranked
  library order fit the budget but answers the wrong question.
- **No place for importance.** "Importance" means the artist you own 150 tracks of, what you
  play, what you liked, what you added last week. bm25 sees text only. Mixing other signals in
  SQL means scoring every match row by row again.
- **The capped alternative** (rank the first ~2,000 matches) is fast but wrong for exactly the
  common case: short prefixes typed while searching.

The owner chose ("there must be a way to get an accurate importance based search fast … we need a
very general model") the own-index option over tantivy and over per-field FTS5. tantivy would be
a second on-disk store to keep consistent, a large dependency, and awkward for per-user signals.

## The index (`chorus-search/src/index.rs`)

There is one `Index` per kind (artists, albums, tracks). Each is immutable once built, and all are
flat arrays ("CSR" style):

- **`vocab`:** every distinct folded word, sorted. A query word is a *prefix*. The words it
  prefixes form one contiguous id range `lo..hi`, found by two binary searches. After that,
  "does this document have a word starting with `gi`?" is an integer range check.
- **`post` / `post_off`:** for each word, the documents containing it. How many documents a prefix
  reaches is `post_off[hi] - post_off[lo]`, with no scan. So the **rarest** query word is picked in
  O(1) to generate candidates.
- **`occ` / `occ_off`:** for each document, its word occurrences (word id, field, which alias,
  position, alias length). Every candidate is scored from these.
- **`prior`:** the importance half of the score, precomputed per document (it doesn't depend on the
  query).

A query: fold and tokenize, then map each word to its range. Candidates come from the rarest
word's postings, deduplicated with a bitset. Each candidate is scored exactly, or dropped if some
word matches none of its fields. Then `select_nth_unstable` cuts the requested page, so paging
always cuts the same ranking. Ties fall back to index order, which is by id, so it's stable.

### Text folding (`text.rs`)

One function is used for both documents and queries, so the two can never disagree:
- NFD, combining marks dropped, lowercase: `Beyoncé` = `BEYONCE`.
- A few letters with no combining mark are spelled out: `ø → o`, `æ → ae`, `ß → ss`, `þ → th`.
- Words are runs of alphanumerics, so `AC/DC` is `ac dc` on both sides.

Query syntax doesn't exist: `AND`, `"`, `*` are plain text.

## The model (`chorus-search/src/model.rs`)

**score = text + importance**, both linear in named features with named weights (`Weights`), so
every ranking can be explained and tuned, and the weights can later be learned from which result
a person picks after searching.

### The criteria, in order of authority

1. **Text relevance decides.** Importance can only reorder matches whose text scores are close.
   Its total weight (`Weights::importance_max`, 0.35) is kept below the smallest gap between text
   tiers: a whole-word name match against a whole-word credit-only match, 0.4 + coverage. The test
   `importance_never_lifts_a_worse_text_match` pins it.
2. **Within text:**
   - where the words matched (name > credit > album);
   - how fully (whole word > long prefix > short prefix);
   - how much of the name the query covers;
   - whether the query reads as a phrase from the start of the name;
   - rare words decide more (idf).
3. **Importance** breaks near-ties: what you own a lot of, what appears often in your library,
   what you added recently.
4. **Id order** is the final tie-break, so results are stable.

Text features:
- **match:** each query word's best occurrence, as *field weight* × *prefix quality*, averaged
  with idf weights. A rare word decides more than a common one.
  - Field weights: name 1.0, credit 0.6, album 0.4.
  - Prefix quality: a whole word counts 1. A prefix counts `0.6 + 0.4 × (typed/len)`, so `gizzar`
    is a strong match for `gizzard` and `gi` a weak one.
- **coverage:** the share of the document's name (best alias) made of query words. `king` covers
  all of a song called "King", but a fifth of "King Gizzard & the Lizard Wizard".
- **start:** the share of query words that match the name's first words *in order*. `night ri`
  reads as typed in "Night Rider Song", but only half in "Night Song Rider".

Importance (`Signals`) is normalized to 0..1 across the index:
- **library_depth:** how many recordings credit the document's first artist (log-scaled). Until
  listens exist, it's the best signal of what matters to the owner.
- **recency:** when the document was added.
- **footprint:** how large its footprint in the library is (log-scaled):
  - for a track, how many releases carry its recording (single + album + live = a known song);
  - for an album, how many tracks it has (a full LP over a one-track single);
  - for an artist, how many releases credit them.

Weights: library_depth 0.2, footprint 0.1, recency 0.05.

**Adding a signal** (play counts, likes, last played, global popularity from ListenBrainz):
`Prior::score` destructures `Signals` exhaustively, so a new field won't compile until it has a
normalization and a weight. Per-user signals (my plays vs. yours) will become a per-user prior
vector added at query time, which costs one array per user, not a second index.

The ranking tests in `chorus-search/src/lib.rs` pin the behaviour the owner asked about, on a
library shaped like theirs:
- `king` puts the song titled "King" first, ahead of 30 King Gizzard tracks;
- the same title by an artist you own more of wins;
- the same song on more of your releases wins;
- the query read in order beats the same words out of order;
- importance never lifts a worse text match;
- accents and case never matter.

## Freshness (`chorus-services/src/search.rs`)

The live index is a snapshot tagged with the **library generation**: the newest `change` row for
`artist`, `release`, `recording` or `assets`. `assets` is included because a known recording
appearing on a known release, as a new track, records only an `assets` change.

- A background task wakes on the store's in-process change notifier, or every 5 s. The poll
  catches `chorusd scan` running as a separate process.
- It waits for writes to settle for 500 ms, but never more than 10 s, so a long scan still shows
  progress. Then it rebuilds if the generation moved.
- The rebuild reads the library on the async reader pool and builds the index on a blocking
  thread. Then it swaps one `Arc`. Queries never wait: they read whichever snapshot is live, at
  most seconds stale.
- The generation is read *before* the library. A write landing mid-read makes the snapshot look
  older than it is, so the next check rebuilds again instead of missing the write.
- Start-up does **not** wait: chorusd serves at once and builds the first index in the
  background (about 0.8 s at 100k). A search arriving before that waits for it. If the first
  build fails, search answers empty and the next rebuild retries.

**Empty queries** (no searchable words) are lists, not searches. Subsonic clients sync the whole
library with `search3?query=""`. Those come from the store in browse order: artists by name,
albums by name, tracks by id.

## Measurements

See PERF.md § "In-memory search".

_Updated in [session-003](../memory/sessions/session-003-2026-12-08.md) — 2026-12-08._
