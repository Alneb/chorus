# Search

chorus searches the library with an index in memory. This page describes what matches, how results are ordered and
how the index stays current. It is for developers and for people who build clients. Searching the streaming services
is described in [DISCOVERY](DISCOVERY.md) §9.

**Why an index of its own:** SQLite's FTS5 ranks row by row, about 40 ms for a common prefix in 100,000 tracks, and
it knows nothing of how much a song matters to the listener.

## Using it

`GET /api/search` needs the `library` scope.

| Parameter | Meaning | Default | Limit |
|---|---|---|---|
| `q` | the words | required | |
| `limit` | results of each kind | 20 | 200 |

The answer holds artists, albums and tracks, and in `lyrics` up to 10 songs with [the words in their
lyrics](#lyrics). `guessed` says that nothing is written as typed and everything found comes close only. An album appears once, whatever its number of editions. The Subsonic
`search3` method uses the same index, and songs of the streaming services follow its answer
([SUBSONIC](SUBSONIC.md#songs-of-the-streaming-services)); Jellyfin's search does the same. An empty query lists artists and albums by name and tracks by
id, which is how Subsonic clients read a whole library.

The apps search on the server while they are online, 25 results of each kind, and wait 3 seconds at most. Offline they
search their own mirror ([MIRROR](MIRROR.md)), which has its own simpler index.

## What matches

- **Every word of the query must match**, each as the beginning of a word in the document. The words may be in
  different fields: `dylan blonde` finds *Blonde on Blonde* by Bob Dylan.
- **There is no query syntax.** Quotes, operators and field names have no meaning.
- **Typing errors are looked past when nothing of any kind matches as typed.** A letter missing, too many, another one or
  two neighbours swapped is one mistake. Words of 4 to 7 letters may have one, longer ones two; shorter words and words
  with digits none. **Why only then:** beside right answers, guesses are noise. A match with a mistake counts 0.7, with
  two 0.49 of the same match typed right.
- **Case and accents don't matter.** Text is decomposed (NFD), marks are dropped and letters are made lower case.
  Letters that don't decompose are replaced: `ø` → `o`, `æ` → `ae`, `œ` → `oe`, `ß` → `ss`, `ł` → `l`, `đ` and `ð` →
  `d`, `þ` → `th`, `ı` → `i`.
- **Names in other scripts are also found by their Latin reading.** How each script is read is in
  [METADATA](METADATA.md#romanised-names).
- **An artist's aliases** are names like the main one.

What the index holds:

| Kind | Indexed when |
|---|---|
| Track | it isn't hidden and something can play it: its own copy or another copy of the recording |
| Artist | they are credited on a release, or on a track that is in the search itself |
| Album | it isn't hidden |

## Lyrics

A query of two words or more is looked for in the lyrics too. Songs that have the words in this order come first, then
those that have all of them somewhere. The last word may be unfinished; case and accents don't matter. Each song comes
with the line that has most of the words. A song that is among the tracks already isn't repeated.

- **Only songs the library has lyrics for**, of any kind: original, translated or in Latin letters. Nothing is asked of
  a lyrics service.
- **An FTS5 index does it** (`lyrics_fts`), not the one in memory: lyrics hold hundreds of times the words of the
  names, and importance to the listener matters less for a line somebody remembers. Triggers on `lyrics` keep it.
- **Typing errors aren't looked past**, and scripts written without spaces are found only by a line's beginning.

## Order of the results

The score is the text match plus a bounded share for importance.

**Text.** Each query word counts by its rarity (`ln(1 + N / (1 + documents))`), by the field it was found in and by how
much of the word was typed.

| Constant | Value | Meaning |
|---|---|---|
| `field` | 1.0, 0.6, 0.4 | the document's own name, the credited artists, the album of a track |
| `prefix_floor` | 0.6 | a prefix counts `0.6 + 0.4 × typed ÷ length`; a whole word counts 1 |
| `text` | 1.0 | the weight of the word matches |
| `coverage` | 0.5 | the share of the name that the query covers |
| `start` | 0.25 | the share of query words that match the name's first words in order |

**Importance.** Each signal is scaled to 0–1, and together they never add more than 0.35.

| Signal | Weight | Meaning |
|---|---|---|
| `library_depth` | 0.2 | recordings by the first artist in the library (logarithmic) |
| `footprint` | 0.1 | for a track, the releases that carry it; for an album, its tracks; for an artist, their releases (logarithmic) |
| `recency` | 0.05 | how recently it was added |

**Why the limit:** importance orders matches of the same quality and never lifts a worse text match above a better
one. The test `importance_never_lifts_a_worse_text_match` holds this. Equal scores are ordered by id, so the same
search always gives the same order.

A new signal doesn't compile until it has a weight.

## The index

The crate `chorus-search` is pure: it reads no database and no clock. It keeps flat arrays:

| Array | Holds |
|---|---|
| `vocab` | every word, sorted, so a prefix is a range |
| `post`, `post_off` | the documents of each word |
| `occ`, `occ_off` | where in the document the word is |
| `prior` | each document's importance |

A query takes its rarest word's documents as candidates, removes those that lack another word with a bitset, scores
the rest exactly and selects the best `limit`. No candidate is skipped by an estimate.

## Freshness

The service `Search` in `chorus-services` rebuilds the whole index when the library changes.

| Step | Time |
|---|---|
| A change is noticed | at once through the notifier, or within 5 s by polling |
| Wait for more changes | 500 ms of quiet, 10 s at most |
| Between two rebuilds | 10 s, doubling up to 80 s while changes keep coming, as during a scan |

- Changes to artists, releases, recordings and files count. The generation number is read before the library, so a
  change during a build causes another build.
- Searches use the old index until the new one is complete.
- The first index is built in the background at the start, about 0.8 s for 100,000 tracks. Searches wait for it. If
  that build fails, searches answer with nothing until one succeeds.

Measured times and memory are in [PERF](PERF.md).

## Several libraries

There is one index for the whole server. Where people have libraries of their own, the service asks it for more than it
needs and leaves out what the asker isn't told of (`Store::told_of`), and asks for more again while too few are left. An
answer has at most 4,096 candidates looked at, so a very common word may show fewer matches than there are.

## In the code

| Part | Where |
|---|---|
| Index and query | `crates/chorus-search/src/index.rs` |
| Weights and score | `crates/chorus-search/src/model.rs` |
| Folding and readings | `crates/chorus-search/src/text.rs`, `romanise.rs`, `scripts.rs`; `crates/chorus-readings` |
| What is indexed | `search_library()` in `chorus-store` |
| Rebuilding | `crates/chorus-services/src/search.rs` |
| Lyrics | `crates/chorus-store/src/lyrics_search.rs` |
