# Manual edits

How a person corrects the library: fields, merges, splits, credits and hidden songs, and how each correction is taken
back. For curators and for developers.

Everything here needs the scope `curate`, except for a person's own marks and playlists. An edit changes the database
only; files are changed separately, in [Tags and files](TAGS-AND-RENAMER.md). In the web app, edits are on the edit page of
an artist, album, song or genre.

## How an edit is kept

- An edit wins over every other source and stays through every scan. `user_override` records which field is fixed.
- A new name becomes the main alias. The old one stays as another alias, so files with the old name still match.
- Every edit is one event in the history. `POST /api/history/{id}/undo` takes it back.

## Editing fields

`PATCH` with the fields to change. A field that is left out stays, and `null` clears one. Several fields in one request
make one event each, so each can be undone alone. The answer is the page as `GET` returns it; for a genre, which has no
page, it is the events.

| Route | Fields |
|---|---|
| `PATCH /api/library/artists/{id}` | `name`, `sort_name`, `kind`, `disambiguation`, `genres`, `relation` |
| `PATCH /api/library/release-groups/{id}` | `primary_type`, `artists`, `genres`, `default_edition` |
| `PATCH /api/library/releases/{id}` | `title`, `date`, `status`, `country` (two capital letters), `barcode` |
| `PATCH /api/library/recordings/{id}` | `title`, `version`, `genres`, `hidden` |
| `PATCH /api/library/copies/{id}` | `provenance`, `service` |
| `PATCH /api/genres/{id}` | `name`, `hidden` ([Genres](GENRES.md#correcting-a-genre)) |

- **`artists`** says who an album is by, on all of its editions: `[{"name": "Burial", "join": " & "}, {"name": "Four Tet"}]`.
  Its songs keep their own artists.
- **`genres`** says what an artist, an album or a song is, the main genre first: `["ska", "punk rock"]`. `null` goes
  back to what the sources say. A song's go before its album's, and an album's before what the files say. An artist's
  count for songs and albums that nothing else gives a genre, or only Last.fm or Bandcamp ([Genres](GENRES.md)).
- **`default_edition`** is the edition that the album shows first. It must be one of the album's; `null` lets chorus
  choose again ([Identity](IDENTITY.md)).
- **`relation`** says how two artists belong together: `{"kind": "member_of", "outgoing": true, "artist": "<uuid>",
  "holds": true}` means "this artist is a member of that one". `"holds": false` takes back what a person stated; what
  MusicBrainz says stays, as the next reading would bring it back.
- **`hidden`** takes a song out of lists. A person's marks on it stay.
- **`provenance`, `service`** say where a copy came from. Setting either fixes the copy's whole origin.

An artist's picture and an album's cover are set as described in [Cover art](COVER-ART.md).

## Merging

`POST /api/merges` joins two artists, albums, editions, recordings or genres:

```json
{ "from": { "kind": "artist", "id": "<uuid>" }, "into": { "kind": "artist", "id": "<uuid>" } }
```

`into` stays. The other's names stay as aliases, and its MusicBrainz id is kept too, so a file with the old name or id
finds the one that stayed. Its old id keeps working in links. Genres set by hand go along too, unless the one that
stays has some of its own. Questions that chorus asks by itself are answered in the
review inbox ([Curation API](API-CURATION.md)).

## Moving a track

`POST /api/library/tracks/{id}/move` with `{"release": "<uuid>", "disc": 1, "position": 3}` puts a track on another
edition. Without `position` it goes to the end of the disc.

- Its files, marks and playlist entries go with it.
- A scan keeps it there, unless the file's tags later name another song.
- It is refused when the edition already has that recording.
- An edition that loses its last track is hidden, so an undo can bring it back.

## Splitting what was joined

If chorus joined two things with a merge, undo the merge. For the rest, split:

| Split | Route | Body |
|---|---|---|
| A recording that is two songs | `POST /api/library/recordings/{id}/split` | `{"tracks": [...]}` |
| Files or streams of a recording that play another song | `POST /api/library/recordings/{id}/copies/split` | `{"copies": [...], "title": "...", "artists": [{"name": "..."}]}` |
| An edition that is two | `POST /api/library/releases/{id}/split` | `{"tracks": [...]}` |
| An album that holds editions of another | `POST /api/library/release-groups/{id}/split` | `{"editions": [...]}` |
| Two artists of the same name | `POST /api/library/artists/{id}/split` | `{"albums": [...], "disambiguation": "UK band"}` |

- What is named goes to the new entity; something must stay behind.
- The two are never merged again by themselves, and scans keep them apart.
- What belongs to a file follows it: its plays, and the playlist entries and choices pinned to it. Likes, ratings and
  other playlist entries stay with the original.
- A recording split off by its tracks takes its name from the first one. Split off by its copies, it gets the `title` in
  the request, and `artists` if they are others. It gets no MusicBrainz id or ISRC.
- A file split off stays on its album, beside the track it shared. A stream split off gets a single of its own.
- For an artist, the albums named go to a new artist of the same name, with the songs that are only on them. The
  `disambiguation` tells the two apart. Songs and streams that arrive later go to the artist of their album. An album or a
  stream that says nothing but the name goes to the first artist.
- The undo is refused once the new part has been used, for example liked. Merge the two instead.

## Credit rules

A credit rule says how one printed text is read. It splits a credit that chorus took for one artist, or joins one that
chorus cut in two.

`PUT /api/library/credit-rules`:

```json
{ "text": "Burial & Four Tet", "parts": [{ "name": "Burial", "join": " & " }, { "name": "Four Tet" }] }
```

- The parts must spell the text exactly, so what is printed doesn't change.
- The rule applies at once to every credit with that text, and to files scanned later. The answer has `rule`, `event` and
  `credits_changed`.
- A second rule for the same text replaces the first. `GET` lists the rules.
- An artist that no credit names any more is removed. An undo brings it back.

## Undo of a user's own marks

A person's likes, stars, ratings and exclusions have a journal of their own.

| Route | Does |
|---|---|
| `GET /api/me/journal` | The caller's changes, newest first |
| `POST /api/me/journal/{id}/undo` | Sets the earlier value again |

- Changes made through any interface are in it, OpenSubsonic included.
- Undoing a like also takes it back at Last.fm and ListenBrainz.
- An undo is refused when the mark has changed since. It is an entry itself, so it can be undone.
- An entry that can't be undone any more is kept for a year.
- Nobody else sees it, and the library's history doesn't list it.

## A playlist's history

| Route | Who | Does |
|---|---|---|
| `GET /api/playlists/{id}/history` | Anyone who can read the playlist | Entries added, removed, moved or matched. `?all=true` adds renames and changes of members |
| `POST /api/playlists/{id}/history/{edit}/undo` | The owner and editors | Takes one edit back. Renames and members: the owner only |

Removed entries come back to their places. An undo is refused when the same entries have changed since. What chorus does
by itself, such as syncing playlist files, isn't in the history.
