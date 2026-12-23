# Cover art on the server

**Status:** built in session 012 (embedded art, the art cache, thumbnails). Code:
`crates/chorus-services/src/art.rs` (choice, cache, thumbnails), `disk_cache.rs` (the LRU trim
shared with the transcode cache), chorus-store `Store::release_art_files`. Served by the native
`GET /cover/{id}` (signed URL) and Subsonic `getCoverArt`; every client (TUI, MPRIS, web,
third-party apps) gets the same picture.

## Why
The owner's library has 837 album folders. 92 have no image file beside the music, and 90 of those
carry the cover inside the tracks' tags (ID3 `APIC` in MP3, FLAC `PICTURE` blocks,
`METADATA_BLOCK_PICTURE` in Opus/Vorbis, `covr` in MP4). Until now the server served only
`cover|folder|front.(jpg|jpeg|png|webp)`, so those albums showed a placeholder in every client.
The owner: "you know the covers are also in the metadata right".

## Precedence: embedded first (the owner's rule)
The owner decided (session 012) that **the cover embedded in the tracks wins over an image file
beside them**. In order:

1. an embedded **front cover** (picture type 3) of the release's tracks, in track order (disc,
   then track number);
2. any **other embedded picture** of those tracks, in track order (MP4 `covr` has no picture type:
   lofty reports it as *other*, so an all-M4A album lands here, which is fine);
3. the **image file** in the release's folder: the first of `cover|folder|front` ×
   `jpg|jpeg|png|webp`, in any letter case (below, "The image file beside the music");
4. for a **single upload that is a version of a song on an album** (`recording_relation`), that album's cover: a frame of a video says little of the song (owner, 2026-12-22). A song with no album here keeps the upload's picture;
5. the **fetched picture**;
6. the cover of **another edition of the same album**, the one in front first (one a person hid is left out). It
   only stands in: a stream's edition still gets its provider's picture when that comes;
7. **no cover**: the same 404 / Subsonic error 70 as before.

Within one file the front cover is preferred over its other pictures. A file that backs several
tracks (a CUE image) is a candidate once.

Why the owner's order and not the common one (sidecar first, see Prior art): the tags are what the
owner curates (tuna writes a square cover into every download, the Spotify/YT tools embed theirs),
while folder images in this library are leftovers of several tools. One consequence to watch:
where an embedded picture is a poor cover (a 16:9 YouTube thumbnail that a downloader embedded),
it now beats a good `cover.jpg`. tuna replaces yt-dlp's thumbnail with a square crop, so the
owner's own downloads are fine; the real-library numbers below count how many releases changed
their cover.

### Which tracks are read
None, to choose. The scanner already reads every file's raw tags once per file version
(`file_tags`, REFACTOR-base-schema.md §3.1), and that JSON lists each embedded picture's type,
MIME type, size and blake3 hash. `Store::release_art_files` returns the release's present local
files in track order with that list; `art::embedded_candidates` ranks them (pure, unit-tested).
Only on a cache miss is one audio file opened, to copy the picture out. So no scanner change was
needed (the lyrics work edits the scanner at the same time) and no schema change.

### The image file beside the music
`art/sidecar.rs` looks in the folder of one of the release's files, then one level up when that folder is
a disc's (`Album/CD1/…` with `Album/cover.jpg`).

| The file lies in | Looked at |
|---|---|
| `Artist/Album/` | that folder |
| `Artist/Album/CD1/` | `CD1`, then `Album` |
| the library directory itself | the library directory: it is the album's own folder |
| `CD1/` directly in the library directory | `CD1` only: a picture in the library directory belongs to no album in particular |

Any letter case (`Folder.JPG`) means listing the folder, and a flat one ("Singles") holds thousands of
files. So each folder's answer is remembered, together with the folder's modification time, which moves
when an entry is added, removed or renamed: a request costs one `stat`. A folder changed in the last
three seconds is not remembered yet, because some file systems count time in steps of two. The memory
holds 16,384 folders and starts over when full. The folder is looked at only when no embedded picture
serves.

## The art cache
Every cover served, embedded or sidecar, is copied once into the server's own **art cache**
directory (`--art-cache`, default `art-cache/` next to the database; never inside the library,
which chorus never writes: read-only mode refuses to start when it would be) and clients get that
copy, served as a file (Range, `Last-Modified`, `Cache-Control: public, max-age=86400`).

- **Keys.** An embedded picture's entry is `e-<blake3 of the picture>`: the hash the scan
  recorded, so a hit needs no file opened, and two albums with the same picture share one entry.
  A sidecar's entry is `s-<blake3 of path, size, mtime>`. A thumbnail is `<entry>-<edge>`. Thumbnails are WebP at quality 80, and so is a picture kept for something outside the library (at most 1000 px), when that is smaller. The library's own covers stay as they came. A downloaded song's file gets the largest picture its provider has (Google's up to 3000 px), asked for again at that moment.
- **A changed file** gets a new picture hash at the next scan (or new size/mtime for a sidecar),
  so it names a new entry; the old one is no longer asked for and ages out.
- **A removed file** is no longer in the store after the rescan, so it is no longer a candidate:
  the next candidate serves (the test removes the only track with art and gets the folder image).
  Between the change and the rescan, a cache hit serves the picture the scan knew; a miss opens
  the file as it is now (if the recorded picture is gone it takes the file's front cover, else its
  first image, and names the entry by that picture's own hash).
- **Bounded:** `--art-cache-mib` (default 512), trimmed least recently used first after every new
  entry; hits refresh an entry's mtime. Writes are `.part` + rename, so a reader never sees half
  an entry. The trim is the transcode cache's, moved into `disk_cache.rs` and shared.
- **Content type** comes from the bytes (`image::guess_format`): JPEG, PNG, WebP, GIF, BMP, AVIF
  become the entry's extension, which is what the file server sends as `Content-Type`. An
  embedded picture whose bytes say nothing falls back to the MIME type its tag declares; one that
  is no image at all (an ID3 `-->` link) is skipped. A sidecar whose bytes say nothing keeps its
  name's type, so the old behaviour (serve the file as it is) holds.

Why a disk cache and not the database: the covers are files to serve with Range and caching
headers, which the file server already does for transcodes; and the DB stays small (the owner
backs it up with the server key). Why copy sidecars too (the owner asked for every cover to go
through the cache): clients get one behaviour, and the thumbnails need an original next to them.

## Fetched pictures [G-102]

When the files and the folder have no cover, one fetched from outside stands in. Order for an
edition: its own embedded picture, its folder image, a picture fetched for **that edition**, a
picture fetched for **its album** (the release group). So album art serves every edition without its
own, and never replaces a file's.

| Source | Gives | Asked by | Switch |
|---|---|---|---|
| Cover Art Archive | front covers (`front-1200`) | the MusicBrainz release, then its release group | `--cover-art-archive` (off) |
| fanart.tv | artists' portraits | the MusicBrainz artist | `--fanart-key-file` (off without a key) |
| Wikidata, Wikimedia Commons | artists' portraits (`P18`, else the free lead image of their Wikipedia article), with author and licence | the Wikidata item MusicBrainz names, else the artist's name and albums (below) | `--wikidata` (**on**, owner 2026-12-13) |

- **Which are asked about:** editions matched with MusicBrainz with no cover of their own, and
  artists with no portrait. fanart.tv comes before Wikidata; the first that answers is kept.
- **An artist no source knows yet** (most, before their albums are matched) is looked for on Wikidata by
  exact name among the items with a MusicBrainz artist id, and taken only when one of up to three of
  *our* album titles is an item by that artist, and by no other artist of that name. Tried live: four
  items answer to "Nirvana"; "Nevermind" picks the right one, a title that isn't theirs picks nobody.
  An artist without an album here isn't asked about. A wrong face is worse than none.
- **What each service is sent:** Wikidata: item ids; for an artist found by name, the name and up to three
  album titles. Wikipedia: the article's title. Commons: the file's name. fanart.tv: the MusicBrainz
  artist id and the key. Cover Art Archive: the MusicBrainz release or group id. All see the server's
  address and the User-Agent with the project's address; none gets a user, a listen or a file.
- **Looked at and left out** (terms read 2026-12-13): **Deezer** (finds by name without a key, but its
  terms forbid keeping copies and using artists' images); **TheAudioDB** (its public key is for
  development projects, apps in a store need a subscription, and third-party pictures need their owner's
  permission); **Openverse** (free pictures by word search, with nothing to tell the artist by);
  **Discogs** (its pictures may only be shown live and for personal use, never kept).
- **"None" is remembered** in `lookup_cache` (a week, then longer each time). A source that is down
  is left alone until the next pass, and the others go on.
- **The bytes** live in the art cache's `fetched/`, named by their hash and outside the byte budget:
  trimming one would mean asking its service again. Thumbnails made from them are in the budget. If
  the cache is deleted, the next pass notices the missing files and fetches them again.
- **What isn't an image** (an error page with status 200) counts as "none".
- **Artists** show their portrait in every client, else one of their albums' covers as before:
  `GET /artist-image/{id}` (signed, from `…/artists/{id}/info`), Subsonic `getCoverArt` with an
  artist's id (`coverArt` is present only when there is one).
- **No Spotify pictures** (METADATA §17 Q14 is unanswered; the default is none).
- Tables: `image` (page, author, licence), `release_image`, `release_group_image`, `artist_image`.

## Streams
A song that is only a stream gets its provider's picture as the cover of its edition, fetched when it
is given its place in the library (`discover/cover.rs`). The picture's address travels inside the
signed search hit, so a client can't name one, and only the providers' own picture servers are asked
(`stream/cover.rs`). The song waits for it 1.5 s at most. An edition that has a cover keeps it.
A song that got a new place (its title read again, taken out of an album it isn't of) leaves its picture
behind, and a picture server may be down at the wrong moment: every hour up to 40 streamed editions
without one are asked for again, the newest first (`cover::fill`). For a YouTube video the address
follows from its id, so nothing is looked up at YouTube itself.

**Search rows** show their picture before anybody plays them: `RemoteHitDto.cover_url` is
`/cover/found/{token}`, the provider's address signed by this server. chorusd fetches it once at
thumbnail size, keeps it in the art cache (LRU with the other entries), and serves it
`public, max-age=604800, immutable`; browsers talk to chorusd only.

**Lists from a source** have no provider picture of their own (owner, 2026-12-14: "all of discovery
recommendations have no covers"). The same token then names the record (`Picture` in
`discover/cover.rs`), never a URL:

| Record | Picture | Fetched by |
|---|---|---|
| MusicBrainz release group | `CoverArt { mbid: Mbid<ReleaseGroup> }` | the Cover Art Archive adapter (`coverart.rs`) |
| catalogue album or artist | `Catalogue { kind, id }` (a 22-character Spotify id) | `CataloguePictures`: the catalogue file's image tables (CATALOGUE.md §4), `i.scdn.co` only |
| MusicBrainz artist or release, Wikidata artist | `Record { record }` | fanart.tv, Wikidata, the archive; then what the record links (its Wikidata item, its Spotify page) |

All three go through `Metadata::outside_picture`: the wired picture sources with their pacing, the
bytes kept in the art cache, and "none" remembered in `lookup_cache` (the background pass's keys), so a
release group with no front cover answers **404**, once, and isn't asked again at every page load.
The catalogue file **has** pictures when it was prepared with the extras (`catalogue-prepare.py`
`write_images`, merged into the file by default); `Catalogue::open` logs `images=true|false`. A
provider's picture is only the fallback: when the day's shelf is prepared, an album whose record has
no picture gets one album search (`Whole::pictured`, then `Whole::provider_picture`). Ids are checked
when signed and when opened (`Mbid::parse`, Wikidata `Q…`, base62): a token never names an address.

## Thumbnails (`size`)
`?size=N` (Subsonic `getCoverArt`, and the native `/cover/{id}` URL) serves a JPEG (quality 85)
whose longest side is the next of **64, 128, 256, 512, 1024** at or above N; above 1024, or no
size, the original. Rounding up to five edges bounds the entries per cover however many sizes
clients ask for. A cover already that small, or one that can't be decoded, is its own thumbnail
(a hard link to the original, so the decision is made once). Decoding is on the blocking pool, two
at a time, with a 256 MiB allocation limit: a 3000² cover is 36 MB decoded.

Not done: AVIF/WebP thumbnails, `immutable` content-addressed URLs (PLAN §3.5) [G-101].

## Prior art
- **Navidrome** (GPL-3.0; design read, no code taken): `CoverArtPriority`, default
  `cover.*, folder.*, front.*, embedded, external`: sidecar first, configurable. The scanner notes
  which track has embedded art so serving doesn't search; resized images go to a size-bounded
  image cache. We take the "know it from the scan" idea (we already had the data) and the bounded
  cache; we take the owner's order instead of the default, and fixed edges instead of any size.
- **Jellyfin** (GPL-2.0-only: design only): extracts an audio file's embedded image with ffmpeg
  into its own cache directory, keyed by the file's path and modification date, and treats local
  folder images as their own image source. We take the "extract once into our own directory, key
  by the source's version" shape; we avoid ffmpeg for this (lofty already parses the tags).
- **gonic** (GPL-3.0): serves image files found in the album folder (`cover`, `folder`, `album`…).
  Whether its current version reads embedded art was not checked this session.
- **beets** (MIT): `fetchart`'s `filesystem` source looks for images in the album folder first;
  `embedart`/`extractart` move pictures between tags and files; mediafile exposes embedded images
  with a type (`ImageType.front`). We take "front cover by picture type".
- **The owner's earlier projects:** coldstore's `music/art.rs` served "the sleeve beside the
  files, or the picture embedded in the tags" (sidecar first, no resizing; its notes predicted
  "a disk thumbnail cache keyed by the same ETag" if covers grew large, which is what this is).
  tuna replaces yt-dlp's 16:9 thumbnail with a square crop when it downloads.
- **Libraries reused:** **lofty** (MIT OR Apache-2.0, already the scanner's tag reader) reads the
  pictures of every container through one `Picture`/`PictureType` model; **image** (MIT OR
  Apache-2.0, already used by the TUI, same features) sniffs types, decodes, resizes and encodes
  the JPEG thumbnails. Credited in CREDITS.md.

## Measured on the owner's library
Read-only scan of the laptop mirror into a scratch database (`chorusd --db <scratch> scan`: 2,739
files, 0 errors, 823 releases), then the ignored test `art::tests::real_library_cover_counts`
(`CHORUS_ART_DB=<scratch db>`), which runs the server's own code for every release and extracts
into a temporary cache. Before = the old rule (sidecar only); after = this design.

| | releases |
|---|---:|
| with a cover before | 739 |
| with a cover after | **823 (all)** |
| served from an embedded front cover | 823 (no release needed the "other picture" step) |
| embedded candidates that failed to extract | 0 |
| embedded now wins over an existing sidecar | 739 |
| … with byte-identical pictures (no visible change) | 730 |
| … with a different picture | **9** |

By folder (a separate count over the scanned files): 836 folders hold audio; 745 have a sidecar,
91 don't. 90 of those 91 have pictures in their own files; the 91st,
`YTMusic/Tracks/King Gizzard And The Lizard Wizard/[2026] Alien Metal` (one Opus file, no
`METADATA_BLOCK_PICTURE`: lofty finds none and ffprobe shows no attached picture), truly has no
picture, but its release is merged with the `King Gizzard & The Lizard Wizard/[2026] Alien Metal`
folder (two tracks with covers), so the release still shows one. The owner's count of 837 folders
and 92 without a cover includes `YTMusic/Tracks/.tuna-incoming`, another player's staging folder:
the scanner never walks hidden directories (`scanner::tests::hidden_work_in_progress_is_not_walked`),
so it is not an album in chorus. Every picture in the library is a front cover (picture type 3).

The 9 releases whose picture changed (embedded vs the old `cover.*`), all Spotify downloads except
the last: *Al Final de Este Viaje…* (720² vs 640²), *Brain Salad Surgery* (640² vs 640²), *Butterfly
3000* (500² vs 640²), *Hilo Negro* (640² vs 640²), *Red (Expanded & Remastered…)* (640² vs 640²),
*Sehnsucht* (500×486 vs 640²), *Terra E Libertà* (300×297 vs 640×635), *Tracce Clandestine*
(640×576 both), *¿Dónde está la ONU cuando más la necesitas?* (YT Music, 500² both). Three of them
now serve a smaller picture than the file beside them (Butterfly 3000, Sehnsucht, Terra E Libertà);
none is a 16:9 video thumbnail. The owner decided embedded stays first even then (see Decided).

Timing (debug build, cold cache, every cover extracted or copied once): 823 releases in 88 s
including the build's startup, i.e. roughly 0.1 s per cover on a miss; a hit is a few `stat`s.

## Tests
`crates/chorus-services/src/art/tests.rs` (ffmpeg makes silence in each container, lofty embeds
generated PNGs, the scanner records them; skipped with a message when ffmpeg is missing, CI
installs it):
`each_container_serves_its_embedded_cover` (MP3, FLAC, Opus, M4A),
`embedded_cover_wins_over_the_sidecar`, `front_cover_beats_other_pictures`,
`sidecar_then_nothing` (fake sidecar bytes kept as they are; no art → `None`),
`changed_and_removed_files_follow_the_scan`, `thumbnails_shrink_and_are_cached`; pure:
`sizes_round_up_to_an_edge`, `front_covers_rank_first_in_track_order` (also refuses a hash that
isn't hex, since it names a cache file). `disk_cache::tests::trim_drops_the_oldest_first_and_spares_parts`.
The real-library count is `real_library_cover_counts` (ignored; see Measured).
The adapter tests (chorus-api `library.rs`, chorus-subsonic `http.rs`) still pass unchanged
through the cache.

## An artist's own picture [G-335]
In order: one a person chose (`PUT /api/library/artists/{id}/picture`, scope `curate`; the web's edit page),
`artist.(jpg|jpeg|png|webp)` in the artist's folder, then the fetched ones.
- **The artist's folder** is the one above the album's (and above a disc's), never the library directory itself,
  and only when every album in it is by that one artist: `Compilations/` is nobody's.
- Read by housekeeping, at start and hourly. One that is gone from its folder is forgotten; a folder that can't
  be looked at (a disk that is away) says nothing.
- A picture's address says which picture it is (`&v=`), so a client that kept the old one asks for the new.

## Open
- An album's cover can't be chosen in chorus yet: the file's own picture or `cover.jpg` is what counts.

## Decided
- A clearly larger sidecar does NOT win over the embedded picture (owner, 2026-12-11): embedded
  first always, simple and predictable. Rejected: "embedded first unless the sidecar has at least
  1.5× the pixels" (one `image_dimensions` per release on a cache miss).

_Written in session-012 — 2026-12-10 (embedded cover art, the art cache, thumbnails)._
