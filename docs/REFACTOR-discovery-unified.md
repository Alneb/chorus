# Discovery, metadata and statistics as one thing

The owner (2026-12-13) asked for the three areas to be measured together, planned as one, and
built. This file holds the measured state (§1–§3), the design (§4–§6), the build order (§7), risks
(§8), open questions (§9) and a running log (§10). It refines [DISCOVERY](design/DISCOVERY.md)
§11–§15, which stays the reference for the owner's decisions; where the two differ, §4 says why.

Numbers marked **measured** were taken on 2026-12-13 for this document. Numbers marked *documented*
come from earlier documents and were not taken again.

## 1. What exists

| Capability | Designed | Built | Tested | Reachable from | State |
|---|---|---|---|---|---|
| Search the stream providers | yes | yes | yes | API, client-core, TUI, web | works; *documented* top-1 92.2 % of 500 songs, 0 confident-wrong |
| Play a found stream (resolve, proxy, cache the URL) | yes | yes | yes | all | works; *documented* p50 2.6 s cold, 0 ms cached |
| Stream cache on disk | yes | no | – | – | G-167 |
| ListenBrainz playlists made for a user | yes | only from files on disk | import tested | playlist import | no sync: G-180 |
| Artist graph | yes | **table only** | – | – | `artist_relation` was never written outside tests, so "related artists" was empty on every real server |
| Release radar, follows, curation feeds | yes | no | – | – | G-182, G-184 |
| Recommender, reasons, feedback | yes | no | – | – | G-183 |
| Discover home | yes | a search page | – | TUI, web | G-314 |
| Matching releases with MusicBrainz | yes | yes | yes | background, inbox | works |
| The Spotify catalogue as a source | yes | yes | yes | background | works where the file is present; *documented* 97–99 % of ISRCs |
| Covers, portraits, biographies | yes | yes | yes | API, TUI | works, off by default |
| Genres | yes | file tags and MusicBrainz | yes | API, TUI | no other source writes them: G-330 |
| Taste for the shuffle (love, stars, skips, last heard) | yes | yes | yes | queue | per song only: nothing per artist or over time |
| Recently and most played, statistics | yes | yes | yes | API, web | per recording; artists and totals added on `main` the same week |

**How the audit was made:** every claim was checked in the code (is the table written, is the function
called outside tests), with `docs/scripts/unused.py`, not taken from the documents. No discovery or
metadata function is unused. What is called only from tests belongs to this plan: the generated
playlists (`create_generated_playlist`, `refresh_generated_playlist`) wait for the radar and the weekly
mix. The waste is in things designed, given a table, and never filled.

## 2. What is stored that a recommender needs

| Needed | Stored | **Measured** |
|---|---|---|
| Who was listened to, when | `listen`, with the artist ids the client sent | a client that knows the artist's MusicBrainz id sends it with the listen |
| … including artists not in the library | the same rows | people play far more artists than they own. A taste built on library rows alone would miss most of it |
| Loves, stars, exclusions | `liked`, `rating`, `star`, `exclusion` | present, per user |
| Who is near whom | nothing | bands and members are in the MusicBrainz artist records already kept; similar artists need a source (§3) |
| What is new | nothing | – |
| What became of a suggestion | nothing | – |

## 3. The sources today

**ListenBrainz answers some requests with a browser check.** On 2026-12-13, public reads only, no
token:

| User-Agent | Answered with JSON | Browser check (status 200, HTML) | Other |
|---|---|---|---|
| `chorus/0.1.0` (what chorus sent) | 0 of 6 | 6 | – |
| the same with "no contact configured" | 0 of 1 | 1 | – |
| with the project's address as contact | 4 of 7 | 2 | 1 × 401 (that endpoint now wants a token) |

ListenBrainz requires a contact in the User-Agent and blocks clients without one
([API documentation](https://listenbrainz.readthedocs.io/en/latest/users/api/index.html),
[their post of 2026-08-24](https://blog.metabrainz.org/2026/08/24/blocked-listenbrainz-services-user-agent-strings/)).
The contact helps and is not the whole story: what triggers the rest is **unknown**. The probing
stopped there; chorus does not try to get past the check.

Two consequences:

1. **A scrobble could be lost.** The client took any 2xx as "delivered" without reading the answer, so a
   checked submission would have been marked sent. Whether submissions are ever checked is not known.
   Fixed first (step 1).
2. **Nothing a person looks at may wait for ListenBrainz.** Everything is fetched in the background,
   kept, and served from the database.

Their playlists (Weekly Jams, Weekly Exploration, Daily Jams) carry an `expires_at` **two weeks** after
they are made: chorus must fetch them in that time and keep its own copy.

**Modelled or fetched twice** (what the plan folds together when it touches them):

| Thing | Where | Plan |
|---|---|---|
| Rate limits and "blocked until" | the ListenBrainz client, the MusicBrainz client, `web.rs`, the stream guard | one gate when the weeklies client is written (step 5) |
| Artist relations | `artist_relation` (by library row, curated), the kept MusicBrainz records | the graph is an index of kept records; `artist_relation` stays for what a person states |
| Who is played most | `heard.rs`, `listen_stats.rs`, the shuffle's taste SQL | one artist-taste reading for discovery (step 2); the shuffle keeps its per-song one |
| "Asked before" memory | `lookup_cache`, `mb_lookup`, `lyrics_lookup` | already planned (METADATA §10) |

## 4. Design: the graph and the taste share one key

**MusicBrainz ids are the key of both.** The listens name artists by it, the sources name neighbours by
it, and most of what discovery is about isn't in the library. Library rows are looked up at the end, to
link a page and to show the library's spelling.

- **`artist_edge`** is an index of kept artist records (`source_record`), written with the record and
  dropped with it. DISCOVERY planned `artist_similarity` between library rows; that could not hold a
  neighbour the library lacks, and would have to follow every merge and corrected link. Keyed by the
  record it needs neither.
- **The metadata brain fetches.** ListenBrainz' similar-artists data set is one more `MetadataSource`
  whose artist records state only neighbours. It gets the same keeping (30 days), the same failure
  classes and the same switch as every other source, and no second cache.
- **Asked about: the library's artists, and those played here five times or more** (owner, 2026-12-13,
  for everybody). One artist id a request and nothing else: no user, listen, count, time or token. The
  ids are asked in id order, so that the order doesn't tell who is played most.
- **Taste** (`ArtistTaste`, `chorus-domain/src/recommend.rs`) adds up listens (a year halves them),
  loved songs, stars and the star mark, on a logarithmic scale. Exclusions, a dismissed artist and one
  star are a hard no.

## 5. Design: what is suggested, and why

`suggest` gives every neighbour of a liked artist its nearness times the taste for the artist it is near
to, and adds these up, so what several favourites agree on rises. Then:

- **never** an artist the user knows (10 listens, a love, a star, a rating), excluded or dismissed;
- at most 3 suggestions led by the same favourite;
- every suggestion carries the favourites it rests on: a client can always say "because you listen to …".

No popularity goes in, so it can't turn into a chart. The rules are pure functions with tests; the store
only supplies counts and edges.

**Rediscover** needs no source: songs played at least 5 times and not for nine months, drawn anew each
day, the much played more often, at most two of one artist.

Later, as DISCOVERY §11 has it: recordings rather than artists, source priors learned from outcomes,
the familiar ↔ adventurous dial, exploration. They need `discover_item` (what was shown, what became of
it), which comes with the first shelf of songs to *play* from outside (step 5).

## 5a. Design: every source proposes, one algorithm picks

The owner, 2026-12-13: "some kind of algorithm to pick artists from each recommendation service, you can
also recommend tracks and albums". Survey: [research/20](research/20-blending-recommendations.md).

1. **A source is a generator.** It gives ranked candidates (artist, album or song), each with its reason.
   All answer from the database, so one that is off, down or empty gives an empty list and nothing else
   changes. First ones: ListenBrainz' similar artists; bands and members (MusicBrainz); shared songs and
   shared genres (the catalogue, two generators: they fail differently); albums and songs missing from
   artists the user plays (catalogue). Later: ListenBrainz' recommendations and weeklies, Last.fm.
2. **Identity before counting.** Candidates are one when they share an id (MusicBrainz, Spotify, ISRC) or
   when our own link says so. Never by name: very many names are shared (§7a). Two candidates that can't
   be joined stay two; that costs agreement, joining wrongly would invent it.
3. **Filter:** known (streamed songs count), dismissed, excluded, rated one star.
4. **Fuse by rank:** `score = sum of weight / (60 + rank)` over the sources that propose it. Scores of two
   services can't be compared, ranks can; agreement lifts by itself.
5. **Room and variety:** every source with candidates gets at least one place in each ten; at most three
   led by one favourite, two by one artist among albums and songs, and a cap per genre where genres are
   known.
6. **The answer says who and why:** each item carries its sources and its reason.
7. **What was shown is stored** (item, sources, ranks, day) with what became of it, so weights can be
   learnt and the blend judged.

**What the test said** (2026-12-13, one history, three cut-offs, the last held back; figures kept
privately). ListenBrainz' similar artists alone find the most of the artists somebody took up later.
Equal weights do **worse** than it: two weak lists dilute a strong one. Weights tuned on the earlier
cut-offs run to their limits (ListenBrainz 2, shared songs ½, shared genres ½) and then come level with it
on the held-back one, never clearly above. So the hoped-for "the blend beats every source" is **not met**
for new artists, and the weights are set by that: ListenBrainz leads, the catalogue's two count a quarter
of it each.

The blend is built all the same, for what this test doesn't measure: the shelf still fills when
ListenBrainz is off or blocks us; each service keeps a place to be judged by what people do with it; and
albums and songs come from sources ListenBrainz' lists don't cover. One history is little evidence: the
weights are to be set again from what is shown and played (point 7).

**Built** (2026-12-13, `chorus_domain::recommend::blend`, `chorus_services::suggestions`, the server's
`suggesting.rs`):

- **Artists** are blended when the home is read: ListenBrainz (2), MusicBrainz' bands and members (½),
  the catalogue's shared songs (½).
- **Shared songs** (`chorus_metadata::neighbours`, `Metadata::shared_songs_pass`, beside the similar
  artists in the server's "neighbouring artists" sweep): the artist's Spotify page comes from its
  MusicBrainz record; the catalogue counts who is credited on the same tracks (the 20 with most in common;
  none for an artist with more than 5,000 credited tracks, where a house band or "Various Artists" shares
  with everybody and the count takes seconds); MusicBrainz' `/ws/2/url` says which of its artists those
  pages are, 25 in one request (a page tied to two artists says nothing and is left out). Kept as the
  catalogue's artist record under our MusicBrainz id, relation `shared_songs`, its nearest at 1: so it
  needs the catalogue file and MusicBrainz, and costs two MusicBrainz requests per artist a month at most
  (none when its record is kept). A neighbour MusicBrainz doesn't know is dropped, never matched by name.
  Measured on 2026-12-13 on the home server's popularity ≥ 1 file: 22–74 ms an artist (367 to 2,173
  credited tracks); the neighbours read right (Massive Attack: Shara Nelson, Elizabeth Fraser, Horace Andy,
  Tracey Thorn, Tricky; Burial: Kode9, Four Tet, The Spaceape). MusicBrainz named about 85 % of them by
  their Spotify page (101 of 120 for six artists); "Various Artists" has one credit here and nobody named.
- **Albums and songs** are found once a day in the background and kept in `suggestion`, so the home waits
  for nobody. A day without an answer leaves the last good one. What was shown in the last 14 days goes to
  the end of the next list.
- **Albums**: the page of each of the 40 artists the user plays most (§7b) says which albums we don't have,
  so the catalogue, MusicBrainz or a provider answers, whichever is there. The newest album of each artist
  first, then the second of each. Only full albums.
- **Songs**: ListenBrainz' own recommendations for the user (those never played), and the best-known songs
  of the twelve artists suggested first. Both name MusicBrainz recordings, so equal ids join them. Both need
  a token since ListenBrainz closed them to strangers: each person's own ListenBrainz account is used, and
  somebody without one has no such shelf. ListenBrainz learns which artists are suggested to them.
  **When ListenBrainz fails** (session 021): one artist's songs that can't be had (a refusal, a timeout)
  only leave that artist out; recommendations LB has none of for the account's name (404 "Cannot find
  user") leave the artists' songs; an outage or a rate limit fails the person's pass, which the next one
  (2 h later) makes up for: logged as `info` for half a day, then one `warn`. A refused token, or a failure
  of our own, is a `warn` each time (it needs somebody). An empty day is never kept, so it is tried again.
  Only the first five of an artist's top recordings are read (LB answers all of them, 4.9 MB for a big
  artist: SINKS-IMPORTS.md §Bounded answers).
- A song to try plays like a listed song without a known stream: it is looked for when somebody wants to
  hear it, and never guessed.

**Not built yet:** shared genres: the test gave them no more than shared songs, and a genre has up to hundreds of thousands of
artists to weigh, so they wait until what is shown says they are worth it.

The test cannot judge point 3's limit for "known": its targets are artists never heard before, so leaving
out everybody ever heard looks good by construction.

## 6. The API

| Route | For |
|---|---|
| `GET /api/discover/home` | the shelves, in order, each with its `kind`; a client skips kinds it doesn't know. Today `artists_for_you` (with `because`) and `rediscover` |
| `GET /api/discover/artists/{id}/related` | an artist page's "Related": bands and members first, then similar, with who says so; `id` is set when the library has them |
| `POST /api/discover/dismiss` | "not interested" in a suggested artist, and taking it back |

### Prior art

[research/13](research/13-discovery.md) holds the survey. Checked again on 2026-12-13, from search
results and project pages only (no code read, licences not verified in the repositories): digarr (MIT),
AudioMuse-AI and MusicSeerr (AGPL-3.0), the Lidify forks. ListenBrainz' own playlist maker (troi) is
GPL-2.0-only: inspiration, never code. **Nothing is reused.** The rules here are two short pure functions
over chorus's own tables; a service beside the server would need a second copy of listens and marks.

## 7. Build order

| # | Step | Gaps | Accepted when |
|---|---|---|---|
| 1 | ListenBrainz: only its own JSON counts as accepted; the contact in the User-Agent | – | a fake that answers 200 with a page loses no listen |
| 2 | The graph, the taste, related artists, the Discover home with two shelves, "not interested" | G-181 part, G-183 part, G-314 part | the home answers in under 200 ms on 100,000 listens; every suggestion has a reason; no known artist among them |
| 3 | **The Spotify catalogue as a main input** (§7a), in this order: (1) which track of the file a streamed song is, so it gets its ISRC, exact title, artists and album, and MusicBrainz is asked by id; (2) provider searches built from the file's exact text, for anything wanted but not owned; (3) features, popularity, type, date and label as claims; (4) which artist is ours, their albums, shared songs and genres as edges of the graph | G-173 part, G-176 part, G-181 part | (1) at least as good as the private measurement, nothing decided by a name alone; (2) on the private evaluation more songs right first and **no** new confident mistake, else it stays off; (4) the right artist wherever a shared ISRC or album can tell, none by name alone; without the file nothing changes anywhere |
| 3b | **The blend** (§5a): generators, identity, fusion, room, caps; shelves of artists, albums and songs that say who proposed what; what was shown is stored | G-183 part, G-314 part | on a held-back stretch of history the blend finds at least as many as the best single source; a source switched off changes nothing but its own places |
| 4 | The TUI's artist page Related (its Discover home came with step 2); Subsonic `getArtistInfo2`, `getSimilarSongs2` | G-186, G-247, G-248 | both reachable without the mouse; a Subsonic client shows them |
| 5 | Follows and the release radar, from MusicBrainz first (its API answers) | G-182 | of the releases of 20 followed artists in 90 days, none missing that MusicBrainz lists |
| 6 | ListenBrainz' weeklies, opt-in per user; the one rate gate; `discover_item` and outcomes | G-180, G-310 | a fake's lists arrive once, survive their expiry there, stay deleted when deleted |
| 7 | Songs from outside: top songs of suggested artists through the providers; learned source priors; the dial | G-183 | over 4 weeks, more than a quarter of what is shown is played through |
| 8 | Feeds, similar listeners | G-184, G-177 | as DISCOVERY §11 |

## 7a. The Spotify catalogue

The owner asked on 2026-12-13 to treat the catalogue file as a main input. It stays **optional**: the
user supplies it, chorus never bundles, downloads or needs it. It answers locally and tells nobody.

Measured on the full file (47.4 M tracks, 15.8 M albums, 5.2 M artists, fetched March to November 2025)
against a real library and history with `docs/scripts/catalogue-cover.py` and one-off scripts. The figures
describe a person's collection, so they are kept privately; the conclusions:

- **ISRCs are nearly all there**, almost all with audio features. Each question takes milliseconds.
- **A name is not an artist.** Very many names belong to several artists in the file. A name alone never
  decides; a shared ISRC, album or song length does, and settles most.
- **Title, artist and length nearly always name the song**, and its ISRC with it. The **album is the weaker
  part**: the most popular matching track's album is usually right, and seven cleverer rules (no
  compilations, the earliest, the most editions, the nearest length …) were no better. So the simplest
  rule is used and the album is a claim that a better source may overrule. Tags are cleaner than video
  titles: the search evaluation must say how real streams do.
- **It foretells few new artists by itself.** Artists somebody took up after a cut-off were looked for
  among what the file offers near their earlier favourites. Shared songs and genres beat chance many
  times over and still fill no shelf. So the file is one voice of the blend there, and leads where it knows
  best: albums and songs missing from artists somebody already plays.

**Finding media with it** [G-170 part]. The stream matcher already has the place for this and nobody fills
it: `stream_evidence::MatchKnowledge::readings` ("other readings of the song with this ISRC"). Only the
search evaluation implements that port, and answers with nothing. So:

1. `readings` answers from the catalogue: exact title, artists, album and length for an ISRC.
2. The ranker judges a provider's row against our tags *and* each reading, and keeps the better fit. The
   version rule stays in front: a reading never turns a live row into the studio song.
3. The evaluation takes the same readings from a file (`--readings`), so both arms run on the provider
   answers already saved and need no new request. That judges **ranking** only.
4. Searching by the catalogue's text instead of ours brings other rows, which the saved answers lack. It
   is a second, separate measurement with live searches, worth making only if the first one helps.

| Shelf or signal | From the file | Weight |
|---|---|---|
| Albums you lack, by artists you play | the artist's albums minus the library's | **leads**; nothing else needed |
| More songs of an artist you play | their tracks by popularity within the artist | **leads** |
| A playable stream for those | the ISRC, title, artists and length go into the stream search as evidence | leads |
| New artists for you | shared songs and shared genres, as two of the blend's sources (§5a) | set by the hold-out test, near equal |
| The why | "made songs with …", "also post-rock" | yes |
| Familiar ↔ adventurous | popularity within a suggestion list, genres far from the profile | later, with the dial |
| New releases | nothing: the file ends in November 2025 | never |
| Artist photos | not used: they come from Wikimedia and the other open sources (COVER-ART.md) | – |

## 7b. Albums and artists in full

Owner, 2026-12-13: an album or artist from a provider opens whole, every track playable, with one save
button and the artist's missing albums; so does an album of which only some songs are files [G-366]. The
service is `chorus-services/src/whole.rs`; it answers `GET /api/discover/album?at=` and
`/api/discover/artist?at=`, where `at` names a page here, at a provider, or in a source.

| Page | Where its list comes from |
|---|---|
| a provider's album | the provider's own list: every row can be played at once |
| one of our albums | the catalogue file (the album most of our tracks are on); else MusicBrainz, when we have an id; else a provider's album of the same title and artist that has half our songs; else only our own songs |
| an artist of ours | the catalogue, found through up to three of their albums, never by name alone; else MusicBrainz by id; else our albums |

- **Complete or not.** `complete` is true only when the list has as many songs as its source says the
  album has. The catalogue file leaves out songs nobody plays, so its lists can be short.
- **Three ways to play.** `ours` (here already), `hit` (a known stream), `find` (nobody has looked yet).
  A `find` row carries a signed description, so a client can only ask for songs this server listed.
- **`find` never chooses.** It returns the sure row, or several for a person to pick from; materialising is
  a separate call.
- **Saving** places the rows with a known stream in one transaction and loves the album. The others are
  looked for in the background (`whole/save.rs`, table `album_save`, woken by the save): only sure
  answers get a place, the rest stay `find` rows for a person to choose. The album is loved as soon as
  one song of it is here. A provider that doesn't answer is asked again every two hours for two days.
  `saving` on the album's page says `looking`, or `nothing` when no song was sure. Nothing is downloaded.
- **Whose album it is.** A page from elsewhere is joined with the album of ours that has its artist and
  title and at least half its songs in the list, so a song without an ISRC is recognised too. A song
  chosen for a row is filed under the page's album, whatever album the provider names.
- **Hidden songs** stay away from the page, whoever lists them. A song whose file is gone is a `find` row.
- **Slow sources.** One of our pages waits three seconds for a source, then shows what is here; the
  question goes on, and its answer is there next time.

Known limits: after a save from another page (`catalogue:…`), the same album's own page (`chorus:…`) doesn't
say that the search is still going on. An edition is chosen by rule (the first official one, the shortest if several), not by what the user has.

## 8. Risks

- **ListenBrainz** may block more. Every shelf works without it, with less in it; MusicBrainz' bands and
  members remain.
- **"Labs" endpoints may change.** An answer that doesn't read is a passing failure; what is kept stays.
- **Listens without an artist id** count only when linked to the library. Artists known only
  from them may be suggested as new.
- **Weeklies and the library:** a stream in any playlist counts as kept, so imported weeklies would fill
  everybody's library with songs nobody chose. G-310 must be answered before step 5 materialises any.

## 9. Open questions

1. Answered (owner, 2026-12-13): the contact sent to ListenBrainz and MusicBrainz is the project's public
   address.
2. Answered (owner, 2026-12-13): similar artists are **on** by default, with a switch
   (`--similar-artists false`). Recommended had been off.
3. Answered (owner, 2026-12-13): artists somebody plays but the library lacks are asked about too, **for
   everybody**. Recommended had been per user. Covers artist ids only, not the weeklies or anything that
   needs a user's account.

## 10. Progress

- 2026-12-13: audit and measurements; this plan.
- 2026-12-13, step 1: `fda1eaf` (only JSON counts as accepted). With the approved contact, 4 of 7 public
  reads got JSON, 2 the browser check and 1 asked for a token; live requests stopped there. **What makes
  ListenBrainz block the rest is unknown**, so scrobbles may still be refused; they now wait instead of
  being lost.
- 2026-12-13: the catalogue measured (§7a) and moved to step 3.
- After merging main: streamed songs nobody kept count as enrichable and known too. Wherever this work
  filters `hidden = 0` (`artist_graph.rs`: `artists_to_relate` and the library look-ups; the catalogue
  step), filter by `hidden`, not `owned`; count listens, not plays (a song handed between devices is one).
- 2026-12-13: **heavy work paused at the owner's wish** (the laptop was overloaded). State: the whole
  workspace compiles with step 2, the TUI's home and the contact. A full test run of ten crates had five
  failures: one real (the client read "not interested"'s empty answer as JSON), four in tests. All five
  are corrected, **none of the corrections has been run**. Uncommitted: the contact (`http.rs`,
  `listenbrainz.rs`, `lrclib.rs`, `musicbrainz/mod.rs`, the server's `musicbrainz.rs` and their tests),
  step 2, and the e2e guard that stops a server whose test failed.
- 2026-12-13: compiling and testing moved to GitHub's CI (`work/**` branches); the laptop does neither.
  First round (`1d78a8d`): everything compiles, all test targets too; clippy stopped it on two signatures
  (corrected), so **no test has run yet**.
- 2026-12-13, not compiled or tested yet: artists' photos by name (`ffb7541`, G-102); album tracks and
  artists' albums from the catalogue and MusicBrainz (`7332116`); albums and artists in full (§7b).
- 2026-12-13, not compiled or tested yet: the TUI's pages for §7b (Enter on a Discover row, `W` on an album
  or artist page, `S` saves); the matcher takes other readings of a song (§7a), used only by the search
  evaluation so far (`--readings`).
- 2026-12-13, **readings measured, kept off:** the catalogue read 82 % of the private sample's songs
  (`docs/scripts/catalogue-readings.py`: artist key, every title word, length within 3 s, most popular).
  With those readings the ranker gained no right answer, only confidence on ones it already had right; the
  strict judge counted two new confident mistakes. By eye one is the right row (the catalogue named the
  session version the person played, which the answer key can't see) and one is a toss-up between two
  spellings of the same album track. That fails §7a's bar (more right, no new confident mistake), so
  production identification does not use readings. What would change it: an answer key that knows versions
  by ISRC, or entries named only by a Spotify id (none in the current exports).
- The list above of what to resume stands for step 2: tests of store, providers, api, client-core, server, tui; clippy; the gate; then commit the
  guard, the contact and step 2 apart. Then the artists' photos (drafted, not applied).

_Updated after session-017 — 2026-12-13 (written: the unified plan and its measurements; shared songs built)._
_Updated after session-017 — 2026-12-13 (readings measured)._
_Updated in session-021 — 2026-12-14 (songs to try when ListenBrainz fails)._
