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
| Bandcamp | Recordings, albums | The tags on the page of a song or an album, whenever chorus reads that page for something in the library; at most once a day |
| Last.fm | Recordings, albums, artists | The top tags, only with the server's [API account](SCROBBLES.md#the-lastfm-api-account), and only for music that nobody gives a genre |

Discogs is not used, because its answers may not be stored.

### Where people write any word

On Bandcamp and Last.fm people tag with whatever they like: places, moods, names, "seen live". A word counts as a genre
only when MusicBrainz, ListenBrainz or the catalogue file already gives that genre to something in this library, compared
by the key below. The rest is dropped and not stored. A server without any of the three gets no genres from here. Of
Last.fm's tags, one used less than a tenth as often as the most used genre is dropped too.

**They count for less** than the others when a song's genres are ranked: a share is multiplied by the source's prior
([Metadata §5.2](METADATA.md)), 0.6 for Bandcamp and 0.3 for Last.fm. The other sources count whole.

**Bandcamp** is asked nothing for this. The pages are read when a person plays, saves, downloads or looks at the music,
or for a missing length. An artist's page on Bandcamp has no tags.

**Last.fm** is asked last. Once the other sources have nothing left to answer, chorus asks about albums that were added
over a day ago and have no genre, then about artists, then about songs: up to 50 of each every ten minutes, one a second.

- Its terms allow no lasting copy. What it said is forgotten after 30 days and asked again if still needed, and
  everything goes when the API account is removed.
- It gives tags only to an API account whose owner has Last.fm Pro. When it refuses, the log says so and chorus asks again
  a day later, also over a restart, or at once with another account or one entered anew.
- It is sent the names of artists, albums and songs. No person's account is involved.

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

The view `track_genre` answers with the first of these that says something:

1. what a person set for the **song**;
2. what a person set for the **album**;
3. what any source says of the **recording**;
4. what is said of the **album**;
5. what is said of the **main artist**.

**By hand.** The genres of a song or an album stand in the place of what every source says, for everybody, and can be
taken back ([Manual edits](MANUAL-EDITS.md)). An album's go before what the files say of its songs: nearly every file
names a genre, so they would change nothing otherwise. They are kept as names, and follow a genre that is renamed or
merged.

An artist's genres can be set by hand ([Manual edits](MANUAL-EDITS.md)). They then stand in the place of what every
source says of the artist, for everybody, and can be taken back. They also stand before what Bandcamp and Last.fm say of
that artist's songs and albums.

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
| `GET /api/library/recordings/{id}/genres`, `…/release-groups/{id}/genres` | Those of one song or album, and whether they are by hand. For curators |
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
