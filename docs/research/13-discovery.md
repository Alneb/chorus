# 13. Discovery: prior art and measurements (phase B, B0)

The question (owner, sessions 005–012, restated 2026-12-11): phase B has **four purposes**:
1. replace Spotify for songs we don't own;
2. find new music;
3. fill holes in the library;
4. play what Atlas captures.

The sources are YouTube / YouTube Music, SoundCloud and Bandcamp for search and streaming. Spotify
is **metadata only**, and that metadata comes from the Anna's Archive scrape of Spotify's catalogue,
never from the Spotify API. **No charts** (owner: "charts are terrible, we need real ways of
discovering music"). Instead, "real discovery" means:
- our own taste-based recommender;
- the artist graph;
- new releases from liked artists;
- human curation;
- "more, there must be something on the internet, check that out".

This note is that survey. The design that uses it is [design/DISCOVERY.md](../design/DISCOVERY.md).
Research date: 2026-12-11. All measurements were taken on the development laptop over its home
link, with public, unauthenticated requests only and no owner data. "Unverified" marks a claim for
which no primary source was read today.

## Contents
1. [Summary: what chorus takes and avoids](#summary)
2. [Discovery methods (the broad survey)](#discovery-methods)
3. [ListenBrainz personalised playlists and tuna's F8 sync](#listenbrainz-personalised-playlists)
4. [Streaming and search sources, measured](#streaming-and-search-sources)
5. [Keeping yt-dlp and ytmusicapi current: auto-update, test, rollback](#keeping-yt-dlp-current)
6. [The Spotify catalogue (Anna's Archive): can it be queried remotely?](#the-spotify-catalogue)
7. [Search quality: what the earlier corpus measured](#search-quality-baseline)
8. [Self-hosted prior art (whole systems)](#self-hosted-prior-art)
9. [Licences at a glance](#licences)

<a id="summary"></a>
## 1. Summary: what chorus takes and avoids

| Area | Source (licence) | Taken | Avoided, and why |
|---|---|---|---|
| Taste model | ListenBrainz's Spark ALS pipeline (GPL-2.0-or-later; design only) | implicit-feedback matrix factorisation as **one candidate source**, consumed through LB's API rather than run by us | running Spark or ALS ourselves: one user's listens are far too few for collaborative filtering; LB already runs it over all its users |
| Taste model | `implicit` (MIT, Python) | the vocabulary (ALS, BPR, confidence weighting) | a dependency: no shared listening corpus to train on |
| Taste model | our own weighted shuffle (design/SHUFFLE.md) | the same taste snapshot (loves, ratings, hates, exclusions, recency) as the personal ranker's features | — |
| Ranking | Spotify's published approach (CF + text + audio, 2014–2015 talks and blogs; design only) | "many candidate generators, one ranker" | the scale: no NLP over the web, no audio CNN trained on a catalogue |
| Artist graph | MusicBrainz relationships (CC0 data) | members, collaborations, side projects, producers, remixers, labels: **factual** edges | — |
| Artist graph | ListenBrainz similar artists (labs API, data CC0; server GPL-2.0-or-later) | session-based co-listening similarity per artist MBID | depending on labs endpoints without a fallback: they are experimental |
| Artist graph | YouTube Music `related` (ytmusicapi, MIT) | ~10 related artists per artist page, measured at 211 ms | — |
| Artist graph | Last.fm `artist.getSimilar` / `track.getSimilar` (API terms: non-commercial use, attribution) | an optional source when the installation has a Last.fm key | making it required |
| Release radar | ListenBrainz fresh releases (`/1/user/{u}/fresh_releases`, `/1/explore/fresh-releases`) | releases from artists the user listened to, past and upcoming, up to 90 days | — |
| Release radar | MusicBrainz release-group browse by artist (CC0) | the authoritative "what did this artist release" | polling every artist daily: 1 req/s budget; batch by staleness |
| Release radar | muspy (AGPL; design only) | per-artist follow lists, release types to include | — |
| Release radar | Spotify catalogue (Anna's Archive) | **nothing** | its snapshot ends in 2025-11: not a new-release source (measured) |
| Human curation | ListenBrainz similar users (`/1/user/{u}/similar-users`) | the loves and top recordings of the most similar users as a candidate source | — |
| Human curation | Bandcamp tags, "supported by" fans, fan collections (unofficial JSON) | tag pages and fan collections as a candidate source | scraping logged-in pages; the endpoints are unofficial, so isolate them behind the provider boundary |
| Human curation | bandcamp-fetch (MIT, Node) | the endpoint shapes (discover, fan collection, tag) as documentation | a Node dependency |
| Human curation | editorial feeds: Bandcamp Daily, blogs, radio station playlists (KEXP, WFMU, NTS) via RSS/JSON | feeds as a candidate source, entries matched like LB playlist entries | sites without a feed or whose terms forbid scraping (RYM, 1001Tracklists): link out only |
| Genre maps | Every Noise at Once (stopped updating in early 2024) | the idea: genre neighbourhoods as a way in | the site itself. The catalogue's `artist_genres` (2.2M rows) are the same Spotify micro-genres, usable as overlap evidence |
| Audio content | bliss-rs (GPL-3.0), Essentia (AGPL-3.0 code; its models CC BY-NC-SA), CLAP (CC0 code), AudioMuse-AI (AGPL-3.0) | an optional generator for "sounds like" over owned and cached audio (G-036) | a required model: non-commercial weights stay optional and user-fetched (owner's rule, 2026-12-09) |
| LB playlists | tuna's F8 sync (ours) | `createdfor` → `/1/playlist/{mbid}` → per-track resolve; weekly playlists filed by ISO week | first-hit `ytsearch1:` matching with no duration check; skip-if-file-exists as the only freshness rule |
| LB playlists | Explo (MIT) | the same idea for Navidrome/Jellyfin ("Discover Weekly for self-hosted") | downloading every recommendation: chorus streams first and keeps only what you own |
| Streams | yt-dlp (Unlicense) as a Python library, ytmusicapi (MIT) | in a sandboxed sidecar | the CLI per call (3.1–3.7 s per resolve, measured) |
| Updates | the Rust `yt-dlp` crate (GPL-3.0-only) | the release lookup + SHA-256 check | the crate itself: it manages a standalone binary (we need yt-dlp *and* ytmusicapi in one interpreter), its checksum is optional, and it has no smoke test or rollback |
| Updates | yt-dlp's own `-U`, update channels, `SHA2-256SUMS(.sig)` | channels and signed sums as the model | self-updating in place: no rollback |
| Catalogue | Anna's Archive Spotify metadata, Hugging Face Parquet mirror (no licence assigned) | an owner-supplied, local, off-by-default import of popularity ≥ 1, as evidence only | remote per-lookup queries: measured not viable (§6) |
| Matching | spotify_to_ytmusic (MIT), spotDL (MIT) | name_key + duration-within-3 s scoring for CSV → YouTube Music | — |
| Matching | coldstore's `music-ytm-corpus.py` (ours) | live captures + `--replay`, a stratified sample of the real library | its unfiltered search (videos first) |

<a id="discovery-methods"></a>
## 2. Discovery methods (the broad survey)

The owner asked for "more, there must be something on the internet". This section lists every
family of discovery method found and says what chorus does with each. They group into six
families:
- **A.** learning from listening (taste models);
- **B.** graphs of artists and recordings;
- **C.** following what you already like (release radar);
- **D.** people (human curation);
- **E.** content (the audio itself);
- **F.** context and serendipity.

### A. Learning from listening (taste models)

**Collaborative filtering (CF).** "People who listen to what you listen to also listen to X".
- The standard technique for implicit feedback (plays, not ratings) is matrix factorisation with
  confidence weights: Hu, Koren and Volinsky, *Collaborative Filtering for Implicit Feedback
  Datasets* (2008), solved by alternating least squares (ALS). Alternatives are BPR (Rendle et
  al., 2009) and item-item co-occurrence.
- **ListenBrainz runs exactly this.** `listenbrainz_spark/recommendations/recording/train_models.py`
  (read 2026-12-11) trains `pyspark.ml.recommendation.ALS`, eight models over a grid of rank,
  lambda and iterations, on all users' listen counts. Its output is served as raw recommendations
  (`/1/cf/recommendation/user/{user}/recording`, per its docs; the docs page answered 429 today,
  so this route is unverified) and as playlists generated by troi (*Weekly Exploration*, *Weekly
  Jams*, *Daily Jams*, yearly *Top Discoveries* / *Top Missed Recordings*).
- Libraries: `implicit` (MIT, Python; ALS, BPR, logistic MF; last push 2026-05), Spark MLlib
  (Apache-2.0), LightFM (Apache-2.0).
- **For chorus:** CF needs many users. A household server has one to a few, so training our own CF
  would learn nothing. **Take LB's CF output as a candidate source** (its recommendations and its
  personalised playlists) and do the *personal* part ourselves: a ranker over our own signals.
  Users who don't use ListenBrainz get the graph, radar and curation sources only.

**Content-based and hybrid.** Spotify's published account (Discover Weekly talks and blog posts
2014–2015; design only) combines three families:
- CF over playlists and listens;
- NLP over what the web writes about artists (blogs, reviews);
- audio models (Sander Dieleman's 2014 convolutional network for cold-start songs).

A ranker then mixes the candidates. **Taken:** the architecture: several cheap candidate
generators feed one explainable ranker. **Avoided:** web-scale NLP and training an audio model.

**Sequential / session models** (GRU4Rec, transformers over listening sessions): state of the art
for "next track", but they need large training corpora. Not for a household server. The
session-based idea survives in LB's artist similarity (below), which we consume.

**Our own personal ranker.** No candidate source knows the user as well as chorus does. chorus
has explicit love/hate, 5-star ratings, shuffle/radio exclusions, every play with its skips and
completion, and what the user owns and pinned. A small model over those (logistic regression or a
hand-weighted linear score, like the weighted shuffle) re-ranks candidates. Each candidate keeps
*why* it was proposed, for DESIGN-UI.md's innovation 7 ("why is this here"). Diversity
re-ranking (maximal marginal relevance, Carbonell & Goldstein 1998) keeps one artist from filling a
list; an exploration share (a fixed fraction of slots for low-confidence candidates, as in bandit
recommenders) keeps the model from closing in on itself.

### B. Graphs of artists and recordings

**MusicBrainz relationships** (data CC0; the web service at 1 request/s with a User-Agent).
- Artist–artist: member of band, subgroup, collaboration, founder, supporting musician, tribute,
  renamed to, is person (alias); chorus's `artist_relation` table already models these kinds.
- Artist–recording/release: producer, engineer, remixer, composer, arranger, performer with an
  instrument. Label rosters; series (a label's catalogue, a festival lineup).
- Recording–recording: remix of, samples, cover (via works: same work, other performer).
- **These are facts, not similarity.** That is good for "side projects of the drummer", "other
  records this producer made", "covers of songs you love". Weak for "sounds like".

**ListenBrainz similar artists** (labs API: `labs.api.listenbrainz.org/similar-artists/json?artist_mbids=…&algorithm=…`).
- Computed from listening sessions: artists played close together in the same session, over all
  users, with thresholds named in the algorithm string (e.g.
  `session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30`,
  GSoC 2023 post). LB's site uses it for artist pages and LB Radio.
- Similar recordings exist in the same family (`similarity/recording` in the Spark tree).
- Labs endpoints are experimental (a forum question on whether they are fit for external use had
  no official answer). **Taken:** as one source, cached with its fetch date, behind a fallback.

**LB Radio** (`GET /1/explore/lb-radio?prompt=…&mode=easy|medium|hard`, documented).
- Returns a JSPF playlist from a prompt grammar: `artist:(…)`, `tag:(…)`, `#tag`, `stats:user`,
  `collection:`, `playlist:`, `recs:user`, `country:`.
- **Taken:** as a generator ("radio from an artist / tag" without building one ourselves); troi's
  code is GPL-2.0-only, so its grammar is reimplemented, never copied (CREDITS already notes this).

**YouTube Music related artists and watch playlists** (ytmusicapi, MIT).
- `get_artist` returns ~10 related artists (211 ms).
- `get_watch_playlist` returns a 50-track radio from a song (583 ms) plus related browse ids.
- **Taken:** related artists as a graph source; the watch playlist as "radio from a song" for
  songs LB doesn't know (G-036's radio, a stream-side generator).

**Last.fm similar** (`artist.getSimilar`, `track.getSimilar`, `tag.getTopArtists`).
- Long-running and broad. The API terms require attribution and non-commercial use; chorus is
  non-commercial.
- **Taken:** optional, off unless the installation has a Last.fm API key (the owner is creating
  one, G-087).

**Wikidata** (CC0): genres, "influenced by" (P737), record labels, movements.
- Sparse for small artists. **Taken:** an optional enrichment for influence edges; low priority.

**Discogs** (data dumps CC0; API terms for the live service): credits, styles, labels.
- Rich for physical releases and electronic music styles. **Taken:** a candidate for M4's
  metadata work, not for B.

**Spotify related artists** (Spotify API).
- Excluded by the owner's rule: Spotify is metadata from the dataset only. The dataset carries no
  "related artists" table. It does carry `artist_genres` (2.2M rows of Spotify's micro-genres,
  Every Noise's vocabulary) and `track_artists`/`artist_albums` (collaboration overlap).
- **Taken:** genre overlap and co-credit as graph evidence from the local catalogue.

**Every Noise at Once** (Glenn McDonald's genre map, built on Spotify data).
- Stopped updating in early 2024 after the author left Spotify (TechCrunch, 2024-02-12); no
  successor found.
- **Taken:** the *idea* of genre neighbourhoods as an entry point, built from the catalogue's
  genres and MusicBrainz/LB tags. **Avoided:** depending on the site.

### C. Following what you already like (release radar)

**ListenBrainz fresh releases** (documented):
- `GET /1/user/{user}/fresh_releases?days=…&past=…&future=…&sort=…`: releases (MusicBrainz
  data) from artists the user has listened to, up to 90 days either side, with a confidence;
- `GET /1/explore/fresh-releases/` for everyone.

**MusicBrainz browse:** `release-group?artist={mbid}&type=album|single|ep`, sorted by first
release date: authoritative, but 1 request/s. For a few hundred liked artists that is minutes
per pass, so poll by staleness (often-played artists daily, the rest weekly).

**YouTube Music artist pages and explore** (`get_artist` albums/singles; `get_explore` →
`new_releases`). Fast; they cover artists MusicBrainz lacks.

**Bandcamp:** following an artist or label gives new-release mails for logged-in fans. Without an
account, the artist page's discography is polled.

**muspy** (AGPL; design only): "follow artists, get notified", with release types to filter.
**Lidarr's import lists** (GPL-3.0; design only): LB, Last.fm and MusicBrainz series as sources
of artists to follow. That is the same shape as "liked artists → radar".

**The Spotify catalogue is not a radar source.** Its `fetched_at` runs from 2025-03-13 to
2025-11-13 (measured in session 012), and nothing newer will come.

### D. People (human curation)

**ListenBrainz similar users** (`GET /1/user/{user}/similar-users`, documented: user names and a
similarity score; `/1/user/{u}/similar-to/{other}`). A user's loves (`/1/feedback/user/{u}/get-feedback`),
top recordings (statistics API) and playlists are public. **Taken:** "people like you loved
these": the loves and recent top recordings of the N most similar users, minus what you already
know. This is the closest thing to a friend's recommendation the open web offers.

**Last.fm neighbours:** retired from the site years ago (unverified); not pursued.

**Bandcamp** (unofficial JSON, isolated behind the provider boundary):
- tag pages (`bandcamp.com/discover/<tag>`; the internal `api/discover/…/get_web`);
- the "supported by" fans on an album page;
- fan collections (`api/fancollection/1/collection_items`, POST with a fan id and a paging token;
  public collections need no login, per bandcamp-fetch and a Stack Overflow answer);
- Bandcamp Daily (editorial, with RSS).

"Fans who bought this album also bought…" is item-item CF computed by humans' wallets, and
it reaches artists no streaming service knows. **Taken:** tags, fan collections of an album's
supporters, and Bandcamp Daily as candidate sources.

**Editorial and blogs:**
- RSS/Atom feeds of blogs and magazines the user subscribes to (Pitchfork reviews, The Quietus,
  Stereogum, small blogs);
- aggregators such as Hype Machine (blog aggregation, unverified API status);
- Reddit communities (`r/listentothis` and genre subs, RSS per subreddit).

Entries are free text ("Artist – Title") or links (Bandcamp, YouTube, SoundCloud). **Taken:**
user-added feeds as a source, each entry matched by merged search like any playlist row.

**Radio and DJ playlists.** Public station playlists:
- KEXP (public JSON API of plays);
- WFMU (playlist pages and RSS);
- NTS (episode tracklists);
- BBC 6 Music (programme tracklists);
- Mixcloud shows with tracklists (API).

These are curated by people whose job is discovery. **Taken:** a station/show feed as a source,
where a machine-readable feed exists.

**Avoided, link out only:** 1001Tracklists (no API; its terms forbid scraping), Rate Your Music /
Sonemic (no API; terms forbid scraping; lists and charts are user-made but the owner rejected
charts anyway), Album of the Year (no API).

**setlist.fm** (API with a non-commercial key): live setlists. Useful for "what does this artist
play live", low priority.

### E. Content (the audio itself)

- **bliss-rs** (GPL-3.0, combinable with AGPL): handcrafted features (tempo, timbre, chroma,
  loudness), song-to-song distance, used by blissify for MPD. Pure Rust, CPU-light.
- **Essentia** (AGPL-3.0 code; the pretrained TensorFlow models are CC BY-NC-SA 4.0): genre, mood,
  instrument classifiers and embeddings (EffNet-Discogs, MusiCNN).
- **CLAP** (LAION, CC0 code; text-to-audio embeddings: "search by description").
- **MERT** (CC BY-NC 4.0 weights): strong music embeddings.
- **AudioMuse-AI** (AGPL-3.0; 3,093 stars, pushed 2026-12-10): a self-hosted service for Jellyfin
  and Navidrome that analyses the library (Librosa, ONNX models, CLAP), clusters it into
  playlists and offers "song paths" and similarity, with a Navidrome plugin. The closest
  prior art for sonic discovery on a self-hosted server.
- **Acoustic fingerprints** (Chromaprint/AcoustID) identify, they don't recommend.

**For chorus:** content similarity only sees audio we have: owned files and the stream cache. It
helps "more like this from my library and what I've streamed". It cannot reach unheard music by
itself. It is an optional generator, with radio's analysis (G-036, M9). Non-commercial weights
follow the owner's 2026-12-09 rule: optional, fetched by the user, never bundled.

### F. Context and serendipity
- **Radio from a seed** (a song, artist, album, tag): LB Radio, YouTube Music watch playlists,
  and our own graph walk. Already a planned feature (G-036, M9).
- **Mood/genre browse:** YouTube Music `get_mood_categories` (51 ms) and mood playlists. These are
  editorial playlists by mood, not charts. Usable as a browse entry, low priority.
- **Time machine:** "what you loved this week N years ago", "albums you rated highly but haven't
  played in a year". Rediscovery from your own history (AudioMuse-AI's pitch is the same). Cheap
  from our own listens; taken as a generator.
- **Fill the gaps of an artist:** "you love 3 songs from this album; here are the other 9"; "you
  have 4 of this artist's 7 albums". Overlaps with *fill holes*: taken.
- **Charts:** rejected by the owner (2026-12-11). Popularity is used only as a weak prior inside
  the ranker (a tie-break against obscure uploads), never as a list.

<a id="listenbrainz-personalised-playlists"></a>
## 3. ListenBrainz personalised playlists and tuna's F8 sync

The owner asked to "download ListenBrainz personalised playlists (Weekly Exploration/Jams etc.)
like tuna does" (port tuna's LB playlist sync, F8).

**What tuna does** (the owner's player; source read 2026-12-11; credentials file not read):
1. `GET /1/user/{user}/playlists/createdfor` (a token is sent when configured) lists the playlists
   ListenBrainz made for the user: title, date, identifier (a playlist MBID URL).
2. For each playlist it has no file for (or every playlist, with "force"): `GET /1/playlist/{mbid}` returns
   JSPF. Per track it keeps the creator, title, album, duration (ms), the recording MBID (from
   `identifier`), and a cover URL from the MusicBrainz JSPF extension (`caa_id` +
   `caa_release_mbid` → an archive.org thumbnail, else the Cover Art Archive front image).
3. Every track is resolved to a YouTube video id with `yt-dlp ytsearch1:"artist title"
   --flat-playlist --print id`. Results go in a JSON cache keyed by lower-cased artist + title (""
   = no match), resolved concurrently with 4–12 workers, because yt-dlp's start-up dominates.
4. Files: weekly/daily playlists go to `<year>/W<iso week>/`, yearly ones to `<year>/`. Each
   playlist is written as `.m3u8` (YouTube watch URLs, `#EXTINF` with duration and
   "artist - title (album)"), the raw `.jspf`, and an enriched `.lbtui.json`.
5. It runs on F8 and at start-up, in a background thread, with progress lines in the footer.

**What chorus keeps:**
- the two calls;
- filing by ISO week;
- keeping the raw JSPF (chorus already reads and writes JSPF);
- the recording MBID as the strongest match key;
- the cover hints;
- background progress with named stages.

**What chorus changes:**
- Matching goes through **merged search** (library first, then the catalogue, then YouTube Music
  filtered songs scored by name and duration), not a first YouTube hit. tuna's `ytsearch1:`
  takes whatever comes first, with no duration or version check. That is the 55 % top-hit class
  of §7.
- Entries live in the DB as a playlist of kind `external` (`source_uri` = the LB playlist URI;
  the schema already has both). Unmatched entries keep their hints and are resolved on play.
- Freshness: LB regenerates the weekly playlists each Monday; chorus refreshes by the playlist's
  identifier and date, not by "a file exists".
- Old weeks are kept (they are history) but can be pruned by a setting.
- It runs per user on the server, with the user's LB token from their sealed sink account (they
  already gave it for scrobbling).

**Explo** (MIT, 2,135 stars, pushed 2026-12-05; "Discover Weekly for self-hosted music systems")
does the same for Navidrome/Jellyfin/Plex: it fetches LB recommendations and downloads them via
YouTube or slskd. It is the confirmation that this is the community's preferred source.
**Difference:** chorus streams first and only downloads what you choose to own.

<a id="streaming-and-search-sources"></a>
## 4. Streaming and search sources, measured

Measured in session 012 (2026-12-11) on the laptop, public queries only. The numbers are kept
here so the design can cite them.

### YouTube Music (ytmusicapi 1.12.1, MIT; monthly releases, 1.12.4 on 2026-11-17; no account)
| Call | Latency | Notes |
|---|---|---|
| `search` unfiltered | 302–685 ms | song rows: 0/5 with an album, 0–1/5 with a duration |
| `search(filter="songs")` | 308–371 ms | 20 rows, 100 % with album and duration: **always use the filtered pages** (coldstore §157w found the same) |
| ISRC as the query | — | useless (an unrelated song); match on name + duration |
| `get_album` | 181 ms | full track list and year |
| `get_artist` | 211 ms | albums, singles, songs, videos, **10 related artists** |
| `get_watch_playlist` | 583 ms | 50-track radio + lyrics/related browse ids |
| `get_explore` | 267 ms | new_releases, moods_and_genres, trending, new_videos |
| `get_mood_categories` | 51 ms | — |
| `get_charts("ZZ")` | 109 ms | not used (no charts) |

### yt-dlp (Unlicense)
- **Cadence:** about 1.7 releases a month over 5 years. In the last 12 months, 14 of 15 releases
  had YouTube fixes, 5 had SoundCloud fixes and 6 had Bandcamp fixes.
- **Silent failure, measured:** the laptop's 2026.10.21 (two releases behind) failed on the
  current YouTube player:
  - the EJS n/sig solver threw `a.addOnDisposeCallback is not a function`;
  - the exit code was still 0, with only WARNING lines;
  - a fallback client still returned opus 251 URLs.

  2026.12.06 in a venv had 0 warnings. **Lesson:** parse warnings as "degraded", run a canary,
  stay current.
- **Resolve times:**
  - one CLI process per resolve: 3.1–3.7 s (one at 6.8 s);
  - in-process (a persistent `YoutubeDL`): 2.1–3.1 s, with tails of 7.1 s and 11–14 s cold.
- **Stream URLs** expire after 6.0 h (`expire=`).
- **Formats:** opus 251 (~135 kbps webm, 48 kHz), 249/250 opus, 140 AAC (129 kbps). The JSON
  carries artist, album, track and release_year for YouTube Music songs.
- **JS runtime:** yt-dlp's external JS challenge solver (`yt-dlp/ejs`, Unlicense) runs on deno,
  node, bun or QuickJS. chorus uses QuickJS (the owner's rule: smallest, no network access of its
  own).

### Bandcamp
- **Search:** the public `POST bandcamp.com/api/bcsearch_public_api/1/autocomplete_elastic`,
  0.37 s, 12 rows typed `a`/`t`/`b` (artist/track/album). The older search path answered 200
  with `{"error":true}` in 2026-08 (coldstore).
- **Resolve via yt-dlp:** 0.9–1.7 s, **mp3 128 only**. Purchases give the real files.

### SoundCloud
- `scsearch10:` from the CLI: 6.3 s (slow).
- Resolve in-process: 0.74–0.79 s, **AAC 160 over HLS** (`hls_aac_160k`; remux with ffmpeg `-c copy`).
- Search entries carry `api.soundcloud.com/tracks/soundcloud:tracks:NNN`: key on the numeric id,
  not the permalink (permalinks change on rename).

### Rust crates for YouTube (crates.io, Codeberg, GitHub)
| Crate | Licence | State | Verdict |
|---|---|---|---|
| rustypipe 0.11.4 | GPL-3.0 | dormant: last release 2025-04-23, last code commit 2025-06-18 | likely broken by YouTube's 2025-11 JS challenges; not for streams |
| ytmapi-rs 0.3.4 | MIT | active (2026-11-07, from youtui) | YouTube Music metadata in Rust; worth a no-auth trial in B1, but one more moving part to keep current |
| rusty_ytdl 0.7.4 | MIT | pushed 2026-01 | YouTube only, no YouTube Music, no SoundCloud/Bandcamp |
| `yt-dlp` 2.11.0 | GPL-3.0-only | active (2026-12-07; a release every ~2 weeks) | see §5 |

**Decision carried into the design:** a long-lived Python sidecar holds yt-dlp (as a library) and
ytmusicapi; Bandcamp search is plain HTTP from Rust. One extractor process serves every provider
yt-dlp covers. When YouTube breaks (monthly), the fix is a `pip` version, not a chorus release.

**Re-measured 2026-12-11 (session 014; [research/19](19-stream-speed.md#results)).** The owner
asked to keep yt-dlp and pointed at the Rust wrappers. Both maintained ones were benchmarked
against the sidecar on the same 12 resolves, same yt-dlp, warm caches:

| Path | p50 ms | p95 ms |
|---|---:|---:|
| the sidecar (yt-dlp as a library, one process kept warm) | 2602 | 3330 |
| `youtube_dl` 0.10.0 (MIT, 2024-04; spawns `yt-dlp -J` per call) | 3629 | 4155 |
| `yt-dlp` 2.11.0 (GPL-3.0-only, 2026-12-07; spawns the binary per call) | 4165 | 4526 |

Both pay a Python start and yt-dlp's imports on every call (+1.0–1.6 s); neither can host
ytmusicapi. Also measured: ytmapi-rs 0.4.0 (now released 2026-12-11) searches at the same speed
as ytmusicapi (~370 ms, network-bound) but fails out of the box in the EU (consent redirect).
The verdict stands: yt-dlp stays in the sidecar; search moved to a native Rust InnerTube client
(research/19 §4).

<a id="keeping-yt-dlp-current"></a>
## 5. Keeping yt-dlp and ytmusicapi current: auto-update, test, rollback

The owner asked for automatic updates with a test and a rollback. He recalled a Rust crate that
auto-updates yt-dlp.

**The Rust `yt-dlp` crate** (boul2gom/yt-dlp, GPL-3.0-only; 2.11.0 on 2026-12-07; 68k
downloads; source read 2026-12-11):
- An async wrapper that **downloads the yt-dlp and ffmpeg binaries** on first use.
  `Downloader::update_downloader()` fetches again.
- The fetcher (`src/client/deps/github.rs`) asks GitHub's `releases/latest`, picks the asset for
  the platform, and takes the SHA-256 from the asset's `digest` field.
  - `fetch_checksum(...).ok().flatten()` makes the checksum **optional**: a missing digest
    installs unverified.
  - No GPG check of yt-dlp's signed `SHA2-256SUMS.sig`.
  - **No smoke test** after an update.
  - **No rollback:** the binary is replaced in place.
- It drives the standalone binary (a PyInstaller/zipapp build), so it cannot host ytmusicapi in
  the same interpreter. The sidecar needs both, plus a persistent `YoutubeDL` object (one CLI
  process per resolve measured 3.1–3.7 s).
- GPL-3.0-only can be combined with AGPL-3.0 (GPL-3.0 §13), so the licence is not the blocker;
  the fit is.

**Verdict:** we take the idea (resolve the latest release, verify its published SHA-256), not the
crate.

**yt-dlp's own mechanisms:**
- `yt-dlp -U` updates a standalone binary in place;
- `--update-to stable|nightly|master[@tag]` picks a channel or a version;
- releases publish `SHA2-256SUMS` and a GPG signature `SHA2-256SUMS.sig`;
- `pip install -U yt-dlp` for the library;
- the `yt-dlp[default]` extra pulls the EJS solver package.

Neither `-U` nor pip offers a rollback or a health gate.

**Prior art for "update, test, swap, roll back":**
- blue-green deployments;
- the A/B system partitions of Android and ChromeOS (install to the inactive slot, boot it,
  mark it good after a health check, else fall back);
- Python's own versioned virtual environments with a `current` symlink (pipx and uv tool
  installs keep one environment per tool).

**Taken (design in DISCOVERY.md §Extractor updates):**
- one virtual environment per version pair (`yt-dlp X` + `ytmusicapi Y` + `yt-dlp-ejs Z`);
- distributions downloaded from PyPI and checked against the SHA-256 digests PyPI's JSON API
  publishes;
- a **canary suite** run against the new environment *before* the switch;
- an atomic symlink swap and a restart of the sidecar;
- a watch period after the swap with automatic rollback to the previous environment;
- the last two environments kept;
- an admin "hold" pin.

<a id="the-spotify-catalogue"></a>
## 6. The Spotify catalogue (Anna's Archive): can it be queried remotely?

### The dataset
- **Contents:** Anna's Archive's scrape of Spotify's metadata (announced 2025-12-20). SQLite
  databases: `spotify_clean` (125 GB), `audio_features` (41.5 GB), `track_files` (105.8 GB),
  `playlists`, `tracks_ranking` (26.6 GB).
- **Rows:**
  - 256,039,007 tracks: ISRC 99.96 %; id, name, album, track/disc number, duration, popularity,
    explicit 100 %;
  - 58,590,982 albums: UPC 99.92 %; label, release date and its precision, type, total tracks,
    popularity;
  - 15,430,442 artists;
  - 348M track–artist and 111.8M artist–album rows;
  - 2.23M artist–genre rows.
- **Snapshot:** `fetched_at` runs from 2025-03-13 to 2025-11-13 (measured, session 012).
- **Mirrors:**
  - Kaggle `lordpatil/spotify-metadata-by-annas-archive`: 19 files, 189.9 GB, labelled
    "Apache 2.0"; downloads need a token;
  - Hugging Face `alpha31476/spotify-metadata-parquet`: public, ungated, 67.08 GiB of zstd
    Parquet in 9,659 parts, a `manifest.json` with per-part row ranges, sizes and null counts,
    and a DuckDB helper script. Its `LICENSE-NOTICE.txt` says: "No explicit redistribution
    license was supplied … No new data license is assigned by this format conversion."
- **Legal context (neutral):**
  - Spotify and the three major labels sued in SDNY on 2025-12-26 (sealed, unsealed 2026-01-16);
  - a TRO on 2026-01-02 suspended several domains;
  - news reports describe a default judgment of about $322M and a permanent injunction in April
    2026;
  - the complaint covers the metadata scrape as well as the audio files;
  - facts are not copyrightable in the US, but the EU has a database right.

  Hence the design rule: **an owner-supplied local import, off by default, used as evidence and
  never as identity, never redistributed.**

### The remote-query measurement (2026-12-11)
Question (owner): can the Parquet copy be **queried remotely** instead of downloaded?

**Method:**
- DuckDB 2.0.1 with `httpfs` and pyarrow 23 with fsspec, in a throwaway venv;
- read-only HTTP range requests against the Hugging Face mirror;
- byte counts from DuckDB's `EXPLAIN ANALYZE` HTTP statistics.

**The file layout decides the answer:**
- **One row group per part** (262,144 rows; a tracks part is 14.6 MB on average). Footers are
  2.4–3.5 KB, written by parquet-cpp-arrow 23.0.1.
- **No page index, no column index, no bloom filters.** So a reader can skip a whole part
  (footer statistics) but nothing smaller: inside a part it reads every projected column chunk
  in full.
- **The key columns are unsorted.** One tracks part's statistics span almost the whole key space:
  `external_id_isrc` from `AEA0D1802710` to `uszxy0800484`, `id` from `000CkW…` to `7zzxcb…`,
  `name` from `!` to Japanese text. A lookup by ISRC, Spotify id or name prunes **no** part.
- The rows are in SQLite rowid order. The manifest gives every part's first and last rowid, so a
  lookup **by rowid** touches exactly one part.
- **Found today:** `tracks_ranking` (track rowid, track name, an `artists` string with
  popularities, album name, track/artist/album popularity, album release date; **no ISRC, no
  duration, no Spotify id**) is **sorted by track popularity, descending**, then by release date:

  | Tier | Ranking parts | Rows (exact) | Bytes |
  |---|---|---:|---:|
  | popularity ≥ 10 | 0–47 | 12,447,764 | 0.48 GB |
  | popularity ≥ 1 | 0–172 | 45,216,197 | 1.52 GB |
  | all | 0–976 | 256,039,007 | 5.77 GB |

  Session 012's estimates (56M and 28M tracks, from 11 sampled tracks parts) were too high: its
  sample over-weighted part 0, the popular head. The exact counts above come from the boundary
  parts (part 172: 127,430 of 262,144 rows have popularity ≥ 1; part 47: 126,997 ≥ 10).

**Network:**
- Ranges are honoured: a 302 to a Xet CDN, then 206.
- A small range costs 0.30–0.36 s warm (0.66 s on the first request).
- Reading one footer through fsspec: 0.96–1.10 s.
- The laptop's link gives 2.4 MB/s on one stream and 1.7 MB/s over 8 parallel streams (link-bound).

**Lookups (DuckDB over HTTP):**

| Query | Parts read | Time | Bytes in | Requests |
|---|---:|---:|---:|---|
| artist + title, ranking part 0 (the popular head) | 1 | 4.70 s | 6.0 MiB | 1 HEAD + 5 GET |
| artist + title, ranking parts 0–9 | 10 | 27.7 s | 63.6 MiB | 10 HEAD + 50 GET |
| ISRC, tracks parts 0–9 | 10 | 39.8 s | 67.9 MiB | 10 HEAD + 67 GET |
| by rowid, the one part picked from the manifest | 1 | 7.9 s | 8.2 MiB | 1 HEAD + 8 GET |
| popularity column only, one ranking part | 1 | 1.0–1.5 s | ~tiny | — |

**Extrapolated, per single lookup:**
- **By ISRC** over all 977 tracks parts: ≈ 6.5 GiB and ≈ 4,900 requests. That is about an hour on
  this link, and about a minute even at 1 Gbit/s.
- **By artist + title** against only the popularity ≥ 1 head (173 ranking parts): ≈ 1.1 GiB.
  That is about 8 minutes here, and 10 s at 1 Gbit/s.
- **By rowid:** 3–8 s and ~8 MiB, but nothing outside the dataset knows a rowid.

Merged search's budget is 150 ms; the library check is a batch of thousands of lookups.
Anonymous request limits on Hugging Face would bite long before that (unverified; the mirror
saw ~2,000 downloads).

**Verdict: remote querying is not viable for lookups.** A remote **batch join** is possible, though:
one pass over only `(rowid, external_id_isrc)` reads ≈ 1 MB per tracks part ≈ 1 GB, for any number
of keys at once. That is exactly what the **one-off preparation script** does. So the fallback the
owner named is the design: **import popularity ≥ 1, converted outside chorus**.

**What the preparation script downloads for popularity ≥ 1** (column sizes measured on tracks
part 500 × 977 parts; table sizes from the manifest):

| Piece | Download |
|---|---:|
| ranking parts 0–172, all columns | 1.52 GB |
| tracks, 7 columns of every part (rowid, id, ISRC, duration, album rowid, track and disc number) | ≈ 6.5 GB |
| albums, the needed columns of 224 parts | ≤ 3.05 GB |
| track–artists | 1.47 GB |
| artists | 0.43 GB |
| artist genres | 0.01 GB |
| **total** | **≈ 13 GB** |

- That is about 1.8 h at this laptop's 2 MB/s, resumable per part (the manifest has every part's
  byte size and row range).
- The output, at about 250 B per track all-in with its indexes, is **≈ 11 GB for popularity ≥ 1**
  (≈ 3 GB for ≥ 10), down from session 012's 14 GB estimate because the tier has 45M tracks, not
  56M.

<a id="search-quality-baseline"></a>
## 7. Search quality: what the earlier corpus measured

The owner: "search quality is very important, must get higher than the 75–80 % of the ytm corpus
work". The baseline is coldstore's `tools/music-ytm-corpus.py` (ours):
- it grades the shipped YouTube Music helper against the owner's real library (2,746 tracks) as
  the answer key;
- it samples tracks, albums and artists stratified by tier;
- it records every raw answer to `captures.json`;
- `--replay` re-scores after a parsing change without the network.

Its recorded runs (2026-08-24):
- **Tracks** (`"artist title"`, 60 sampled): **75 % found at all**; the top hit was right for only
  **55 %** (a later run: 67 %); 70 % within the first 3. 31 of 60 first rows were *videos*
  (uploader rips), because the search was unfiltered.
- **Albums** (40 sampled): 58 % matched a release row in that run; opened releases carried 93 %
  of the owner's tracks. "80 % of releases" is the figure quoted for the later run.
- **Artists:** 100 % matched.

**Why it missed** (from the run's miss list; categories, not the owner's files):
1. **Unfiltered search:** videos outrank songs. Fixed by `filter="songs"` (§4: 100 % rows with
   album and duration).
2. **Translated or transliterated titles:** a Japanese game soundtrack whose library title is the
   English name and whose YouTube Music title is Japanese, or both.
3. **Live versions and medleys:** "(En Vivo)" rows with long feature credits outranking the
   studio song, and the reverse.
4. **Composer vs performer credits** on soundtracks (the library credits the composer; the
   upload credits a "Sound Team" or an uploader).
5. **Accent and spelling variants of the artist** (Farías / Farias) and look-alike artists
   (Chango Farías Gómez vs Chango Spasiuk for "Búsqueda").
6. **Album name variants:** "(Remastered)", "Expanded Motion Picture Soundtrack", "OST" vs
   "Original Soundtrack".
7. **Releases split differently:** "Thick as a Brick (Part 1/2)", "Tubular Bells, Part One/Two"
   exist on YouTube Music under other track splits.

**Implications for the target** (design: DISCOVERY.md §Search quality):
- "Found at all" is the wrong headline. Measure **top-1 correct**, top-3, **wrong-version-at-top**
  (a live or remix where the studio song was wanted) and **confident-wrong** (a match we would
  auto-accept that is wrong).
- Features that address the misses: duration within a tolerance (spotify_to_ytmusic uses 3 s),
  album agreement, version words (live, remix, edit, remaster, instrumental, acoustic, demo,
  karaoke) as a typed `Version` on both sides, artist aliases (our `artist_alias` incl.
  romanised names), and **ISRC evidence from the catalogue**: YouTube Music's song rows carry no
  ISRC, but the catalogue maps the library's ISRC to Spotify's exact title, album and duration,
  which then match YouTube Music's row far more precisely than the file's own tags.

<a id="self-hosted-prior-art"></a>
## 8. Self-hosted prior art (whole systems)

| Project | Licence | Last push | Relevant for |
|---|---|---|---|
| Spotube | AGPL-3.0 | 2026-12-08 | plugins for metadata and audio sources (JS plugins run by Zipline) |
| Navidrome plugins | GPL-3.0 | — | Extism WASM plugins: MetadataAgent, Scrobbler, lyrics, **similarity**; manifest permissions; host HTTP/KV/cache |
| AudioMuse-AI | AGPL-3.0 | 2026-12-10 | sonic analysis and playlists for Jellyfin/Navidrome |
| Explo | MIT | 2026-12-05 | LB recommendations → downloads (Discover Weekly for self-hosted) |
| Nuclear | AGPL-3.0 | 2026-12-09 | stream-from-anywhere desktop player |
| Harmony | MIT | 2026-12-08 | multi-provider metadata merge, GTIN lookups |
| Alistral | MIT | 2026-12-10 | ListenBrainz power tools (radio, unlinked listens) |
| Tubifarry | MIT | 2026-11-23 | Lidarr plugin: YouTube and Soulseek |
| Lidarr | GPL-3.0 | — | import lists (LB, Last.fm) as "artists to follow" |
| slskd / soularr / sockseek | AGPL-3.0 / GPL-3.0 / AGPL-3.0 | — | acquisition (M5, not B) |
| spotDL, spotify_to_ytmusic, exportify | MIT | 2026-12 / 2026-10 / 2026-10 | CSV → YouTube Music matching, the CSV format |
| beets `missing` plugin | MIT | 2026-12-08 | fill holes |
| Feishin, Tauon, Finamp | GPL-3.0 / GPL-3.0 / MPL-2.0 | — | client-side discovery views |
| Symfonium, Plexamp | proprietary | — | inspiration only (Plexamp's "Sonic Adventure" / "Sonic Sage") |

The owner's own prior art:
- coldstore's `acquire/{ytdlp,ytm,bandcamp,soundcloud}.rs`: one yt-dlp command builder, serve
  the stream untouched (no re-encode), facet the YouTube Music search;
- coldstore's corpus tool (§7);
- tuna's F8 sync (§3), its mixed result list with videos last, show-more pagination, and its note
  that `get_artist` raises `KeyError` on some artists.

<a id="licences"></a>
## 9. Licences at a glance
- **Usable as dependencies (behind our adapters):**
  - yt-dlp (Unlicense), yt-dlp-ejs (Unlicense), ytmusicapi (MIT), QuickJS (MIT);
  - optional: ytmapi-rs (MIT), bliss-rs (GPL-3.0, combinable).
- **Designs and contracts only:**
  - ListenBrainz server and troi (GPL-2.0-or-later / GPL-2.0-only), Jellyfin (GPL-2.0-only),
    Essentia models (CC BY-NC-SA), MERT (CC BY-NC), Plexamp and Symfonium (proprietary);
  - the Rust `yt-dlp` crate (GPL-3.0-only): not used, by fit, not by licence;
  - bandcamp-fetch (MIT, Node): endpoint shapes only.
- **Data:**
  - MusicBrainz, ListenBrainz dumps and Wikidata are CC0;
  - Discogs dumps are CC0; the Discogs API has its own terms;
  - the Last.fm API: terms of use, non-commercial, attribution;
  - the Spotify dataset: no licence assigned, under litigation. It is an owner-supplied, local,
    optional import, and chorus never ships or redistributes it.

_Written in session-013 — 2026-12-11 (B0 survey: discovery methods, LB playlists, sources, updates, the remote-query measurement, search-quality baseline)._
_Updated in session-014 — 2026-12-11 (Rust wrappers re-benchmarked)._
