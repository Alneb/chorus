# Genres

Where chorus gets genres from, how it decides which genres a song has, and how they are browsed. For developers.

## Where genres come from

Every genre is a [claim](METADATA.md) on a recording, an album or an artist. The claims of all sources are kept side by
side; none replaces another.

| Source | Says it of | Notes |
|---|---|---|
| File tags | Recordings | One value is split at `;` and at ` / ` with spaces. `Pop/Rock` and `Folk, World, & Country` stay whole. A bare number is dropped |
| MusicBrainz | Recordings, albums, artists | From matched entities. The votes become a share of the most voted genre; genres voted down are left out |
| ListenBrainz | Recordings, albums, artists | For anything with a MusicBrainz id, 25 ids a request, each again after 180 days. Only tags that are genres. Follows `--similar-artists` |
| The [catalogue file](CATALOGUE.md) | Artists | All genres count alike |

Discogs is not used, because its answers may not be stored.

## The tables

| Table | Holds |
|---|---|
| `tag` | Each spelling's key, once |
| `genre` | The genres that people see |
| `tag_genre` | Which genre a tag means. The tag spelled like a genre's name always means that genre |
| `entity_tag` | An entity's tags with their source and share. Derived: it is rebuilt from the claims whenever they change |

The key is the [name key](METADATA.md) without spaces, so "Hip Hop", "hip-hop" and "HipHop" are one genre, and so are
"R&B" and "R and B". A tag heard for the first time makes its own genre. MusicBrainz's spelling names a genre when it is
known, otherwise the first spelling heard does.

## Correcting a genre

For people who may curate. Every change is one event in the history and can be undone ([Manual edits](MANUAL-EDITS.md)).

| Change | What it does |
|---|---|
| Rename | The genre gets the new name, in every list and app. Its tags stay with it, so a file with the old name still counts |
| Hide | It is in no list, and no song shows it. Its songs stay |
| Merge | The tags of one genre go to the other. The old id leads to the one that stayed |

- **They hold.** Sources only say tags, and which genre a tag means is kept apart. So nothing a scan or a source brings
  later changes a correction: a name given by hand is not respelled by MusicBrainz either.
- **A name is taken** while something is of the genre that has it: the rename is refused, and the two can be merged
  instead. A name that nothing is of any more is taken over.
- **What names a genre follows it:** the genres set by hand for an artist are respelled, and a smart playlist's rule goes
  on matching by the old name.
- **Undo goes backwards.** A rename can't be undone while a later rename or merge of the genre stands.

## Which genres a song has

The view `track_genre` answers, in this order:

1. what any source says of the **recording**;
2. only if there is nothing, what is said of the **album**;
3. only if that is silent too, what is said of the **main artist**.

An artist's genres can be set by hand ([Manual edits](MANUAL-EDITS.md)). They then stand in the place of what every
source says of the artist, for everybody, and can be taken back.

**Why** the levels aren't mixed: an artist's "electronic" must not be added to a song whose file says "ambient".

An album is listed under a genre when one of its songs has it. Hidden songs, albums and genres are left out. A song shows
five genres at most, strongest first.

## Reading them

| Where | What |
|---|---|
| `GET /api/genres` | All genres with song and album counts |
| `GET /api/genres/index` | Every genre with the ids of its songs and albums, for a client to keep |
| `GET /api/genres/hidden` | The hidden ones, for curators |
| `PATCH /api/genres/{id}` | `name`, `hidden`. Answers the event of each change |
| `GET /api/genres/{id}/tracks`, `…/albums` | Pages: `offset`, and `limit` (default 50, at most 500) |
| `GET /api/library/random-tracks?genre=` | A mix of one genre |
| OpenSubsonic `getGenres`, `getSongsByGenre`, `getAlbumList` and `getAlbumList2` with `type=byGenre`, `getRandomSongs?genre=` | By name, in any spelling. An unknown genre gives an empty answer |
| OpenSubsonic songs and albums | `genre` (the strongest) and `genres` |
| Terminal app | `g e` lists them; `Enter` opens or plays; `g m` starts a mix |

**Offline.** A client keeps the index and reads the genre pages from it. It asks again once a day, or an hour after the
last time when a sync brought something new. An index that hasn't changed isn't sent again. A mix of one genre needs the
server.

## Licence of the data

MusicBrainz's genres and votes are licensed CC BY-NC-SA 3.0. Each server fetches them for its own use; chorus ships none.

## Limitations

- Genres from Last.fm and Bandcamp are not used [G-330].
- People can't add genres of their own to a song or an album [G-331].
