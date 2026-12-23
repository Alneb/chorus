# Genres

How chorus knows a song's genres, and how people browse by them [G-245, the genre part of G-057].
It implements the first step of [METADATA.md](METADATA.md) MD4.

## What was asked
The owner chose (session 005): every source's genres kept apart, plus one curated list. No source's
opinion overwrites another's, and "dubstep" is one genre no matter how it is spelled.

## Prior art
| Project | What it does | Taken / avoided |
|---|---|---|
| beets `lastgenre` (MIT) | maps free tags onto a canonical tree, by a whitelist file | taken: tag → genre as a separate mapping. Avoided: dropping what the whitelist lacks; a tag nobody mapped is still a genre here |
| Navidrome (GPL-3.0) | splits tag values on configured separators, one `genre` table, several per song and album | taken: several per song, split rules for files. Avoided: its album genres are the union of its songs'; here an album has its own claims too |
| MusicBrainz | a curated genre list; entities are tagged and the votes counted | taken: its spelling names a genre, its vote counts are weights |
| OpenSubsonic | `genre` (one) and `genres` (`ItemGenre` list) | both are answered |

Nothing was copied.

## Where genres come from
Every genre is a **claim** like any other fact (METADATA.md §6), on a recording, a release group or an artist:

- **Files:** the genre field, on the recording. One value is split at `;` and at ` / ` with spaces around
  it. `Pop/Rock` and `Folk, World, & Country` stay whole: they are real names in Discogs and iTunes.
  A bare number (an untranslated ID3v1 code) is dropped.
- **MusicBrainz:** the genres of a matched release's recordings and group, and of artists. Votes become
  shares of the most voted genre, kept as the claim's confidence. Genres voted down are left out.
- **ListenBrainz** (with `--similar-artists`, since it is the same service) [G-330]: the genres people voted for an
  artist, an album or a song with a MusicBrainz id, 25 ids a question (`/1/metadata/…?inc=tag`), each entity again after
  half a year. Only tags that are genres (`genre_mbid`): "seen live" isn't one. It reaches what no matched MusicBrainz
  release speaks for.
- **The catalogue** [G-330]: an artist's genres, by the Spotify page MusicBrainz names. No votes, so all count alike.
- **Discogs** is never a claim: its API's answers may not be kept (METADATA.md); its CC0 dumps could be.
- Last.fm and Bandcamp would only have to state `genre` claims [G-330].

The field policy is `Union`: every value is kept, each with its sources. There is no winner.

## The tables
`entity_tag` is **derived**: when an entity's genre claims change, `WriteTx::settle_tags` rebuilds that
entity's rows from them, one row per (tag, source) with the strongest share. Rows that stay true keep
their id. `user` rows are a person's own tags, not claims; nothing writes them yet and the rebuild leaves them alone.

`tag` holds each spelling's key once; `genre` is the curated list; `tag_genre` maps one onto the other.
A tag heard for the first time makes its own genre. Curating (renaming, hiding, merging two genres,
the tree) edits `genre` and `tag_genre` and never the claims [G-331].

**One genre, several spellings:** the key is the name key without spaces, so "Hip Hop", "hip-hop" and
"HipHop" meet, and "R&B" meets "R and B". MusicBrainz's spelling names the genre once known; until then the first one heard does.

## Which genres a song has
The view `track_genre` answers it, in this order:
1. what any source says of its **recording**;
2. only when nothing is said there, what is said of its **album**;
3. only when that is silent too, what is said of its **main artist**.

A fallback never mixes with a real answer: an artist's "electronic" must not be added to a song its
file calls "ambient". An album is listed under a genre when at least one of its songs has it. Hidden
songs, albums and genres are left out. A song shows at most five genres, strongest first.

## Reading them
| Where | What |
|---|---|
| `GET /api/genres` | the list with song and album counts |
| `GET /api/genres/index` | every genre with the ids of its songs and albums, for a device to keep |
| `GET /api/genres/{id}/tracks`, `…/albums` | pages (`offset`, `limit`: default 50, at most 500) |
| `GET /api/library/random-tracks?genre=` | a mix of one genre by the user's shuffler |
| Subsonic `getGenres`, `getSongsByGenre`, `getAlbumList(2)?type=byGenre`, `getRandomSongs?genre=` | by name, in any spelling. A genre the library lacks has no songs: an empty answer, never songs of another one |
| Subsonic songs and albums | `genre` (the strongest) and `genres` |
| TUI `g e` | the list; Enter shows a genre's songs, Enter again plays from there; `g m` a mix of it |

**Without the server** [G-332]. A tag change sends no sync change: genres move with every source refresh, and a
field on each song would copy the library again each time. So a client asks for all of it at once
(`GET /api/genres/index`: each genre with the ids of its songs and albums, in the server's order), after a sync
pass: once a day, or an hour after the last time when the pass brought something. It says which version it
holds, and an unchanged index isn't sent. Offline, the genre pages are read from it and from the mirrored
albums, each genre with the same album's cover as the server gives it (`shown_album`); a song or album gone since is left out. A mix of one genre still needs the server.

**Cost.** The view has no aggregate, so a genre or a track given by the caller reaches an index of each arm (checked with `EXPLAIN QUERY PLAN`).

## Licence of the data
MusicBrainz's genres and votes are supplementary data under CC BY-NC-SA 3.0. Each server fetches them
for its own use (METADATA.md §17 Q8); chorus ships none.
