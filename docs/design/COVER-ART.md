# Cover art

Which picture chorus shows for an album, an artist or a stream, where the pictures are kept, and how they are served. For
administrators and developers.

## Which cover an album shows

The first of these that exists:

1. the one a person **chose** for the album: `PUT /api/library/release-groups/{id}/picture` (scope `curate`, at most
   20 MiB), or the edit page in the web app. Every edition shows it, and `DELETE` takes it back;
2. a **front cover embedded** in one of the edition's tracks, in track order;
3. **another picture embedded** in them;
4. an **image file beside the music** (below);
5. for a single upload that is a version of a song on an album here, that **album's cover**;
6. a **fetched picture** for the edition, then for its album;
7. the cover of **another edition** of the same album;
8. none: 404, or error 70 in OpenSubsonic.

The scan records which files hold which pictures, so choosing opens no audio file. An embedded picture always goes before
a file beside it, whatever their sizes. A chosen cover changes no file; [writing tags](TAGS-AND-RENAMER.md) can put it
into the files that have no picture.

### The image file beside the music

The name is `cover`, `folder` or `front`, with the extension `jpg`, `jpeg`, `png` or `webp`, in that order and in any
letter case.

| The songs lie in | Where chorus looks |
|---|---|
| `Artist/Album/` | That folder |
| `Artist/Album/CD1/` | `CD1`, then `Album` |
| The library directory itself | The library directory |
| `CD1/` directly in the library directory | `CD1` only |

A folder is listed again only when its modification time has changed.

## An artist's picture

The first of these that exists:

1. one that a person chose: `PUT /api/library/artists/{id}/picture` (scope `curate`, at most 20 MiB), or the edit page in
   the web app. `DELETE` takes it back;
2. `artist.jpg`, `.jpeg`, `.png` or `.webp` in the artist's folder;
3. a fetched one.

The artist's folder is the one above the album's. It counts only when every album in it is by that one artist, and never
when it is the library directory. These files are looked for at the start and every hour. An artist without a picture is
shown with one of their covers.

## Fetched pictures

When neither the files nor the folder have a picture, one from outside can stand in.

| Source | Gives | Needs | Option |
|---|---|---|---|
| Cover Art Archive | Front covers | A matched MusicBrainz album | `--cover-art-archive` (on), and the setting `cover_lookup` |
| Deezer, then Apple | Covers of suggested songs and albums that are not here and have none from the archive or the catalogue file | The same artist and title | With the Cover Art Archive's option and setting |
| fanart.tv | Portraits | A matched MusicBrainz artist and a key | `--fanart-key-file` |
| Wikidata and Wikimedia Commons | Portraits, with author and licence | The artist's Wikidata item, or the name and an album ([details](ARTIST-INFO.md)) | `--wikidata` (on) |
| YouTube Music | Portraits of artists nothing else pictures: 15 an hour, the last heard first | The page a streamed song told is theirs, else one of that name that has a song or album of theirs that is here | Streaming (on) |
| The [catalogue file](CATALOGUE.md) | Covers and portraits | A catalogue file prepared with its extras; an artist by their Spotify page, else as the file credits them on a song of theirs that is matched | `--catalogue` |

- The first that has a picture is kept; YouTube Music is asked last.
- "None" is remembered for a week, then longer; for a suggested new release, less than a day, as its cover often comes
  in its first days. A source that is down is left alone until the next pass.
- The tables are `image` (page, author, licence), `release_image`, `release_group_image` and `artist_image`.

[Services](SERVICES.md) lists what each one is sent.

## Streams

A song that is only a stream gets its provider's picture as its cover, fetched when the song gets its place in the
library. The song waits for it 1.5 seconds at most. Every hour up to 40 streamed editions without a picture are asked for
again, the newest first. A picture that shows nothing (SoundCloud's grey head) counts as none.
SoundCloud is asked by the song's number (its public oEmbed address) when no search named the picture.

Search results and recommendations show pictures of things that aren't in the library. Their address is
`/cover/found/{token}`, where the token is signed by the server and names either a provider's picture or a record of a
metadata source. A client can't make the server fetch another address, and the browser talks to chorus only.

An artist from outside the library whose portrait nobody has is shown with the front cover of one of their albums, from
MusicBrainz's list of them. A portrait that is found later goes before it. The pictures of suggestions are fetched when
the day's lists are made ([DISCOVERY](DISCOVERY.md#11-suggestions)).

Without any picture, clients show the name's first letter or digit, or a note when it has none.

## The art cache

Every picture that is served is copied once into the art cache, never into the library.

| Option | Default | Meaning |
|---|---|---|
| `--art-cache` | `art-cache/` beside the database | The folder |
| `--art-cache-mib` | 512 | Its size. The entries that were used least recently go first |

- An embedded picture is named by its hash (`e-…`), so albums with the same picture share an entry. A file beside the
  music is named by its path, size and time (`s-…`).
- Fetched pictures lie in `fetched/` and don't count towards the size, because losing one means asking its service again.
  When the folder is deleted, they are fetched again.
- The library's own covers are kept as they are. A picture for something outside the library is kept as WebP, at most
  1000 pixels wide or high.
- When a file changes, its new picture is known after the next scan: at once with `--watch` (on), else with the scan
  that is started next, like its tags. chorus's own changes to files start a scan themselves.

## Thumbnails

`?size=N` returns a WebP picture (quality 80) whose longest side is the next of 64, 128, 256, 512 and 1024 pixels at or
above `N`. Without `size`, or above 1024, the original is returned. A picture is never enlarged. **Why** five fixed sizes:
a cover then has at most five entries in the cache.

## Addresses

| Route | Serves | A client may keep it |
|---|---|---|
| `GET /cover/{id}` | An edition's cover; the address is signed. `v=` changes with the picture | Until the signature ends |
| `GET /cover/playlist/{id}` | A playlist's picture; signed | Until the signature ends |
| `GET /artist-image/{id}` | An artist's picture; signed. `v=` changes with the picture. Without a portrait, the cover of one of their albums | Until the signature ends; a cover, one day |
| `GET /cover/found/{token}` | A picture of something outside the library | One week |
| OpenSubsonic `getCoverArt` | The same pictures, by album, song or artist | One day |

The signed routes answer a 404 that a client may keep for an hour when there is no picture.

### When a cover changes

The server keeps a mark for the cover of each edition (`release.cover_mark`), made from the pictures the edition could
show, in their order. The mark is the `v=` of the address.

- The marks of an album are made again a few seconds after it changes, and all of them at the start and every hour. The
  hourly look finds a new `cover.jpg` that no scan saw. It opens no audio file.
- **Another picture** gives another address, and clients hear that the album changed.
- **No picture** gives no address: `cover_url` is empty, and nobody asks. When one is found later, clients hear that the
  album and its songs changed.
- An edition nobody looked at yet has an address without `v=`.
- An app that keeps covers by the album, such as the Android app, asks once a day whether a kept one is still right.

An address still ends with its signature, once a week, so a browser fetches a cover again after that at the latest.

## Limitations

- Editions of one album can't have different chosen covers.
- Pictures are chosen in the web app; the other apps show them, but have no picture picker.
- A chosen picture is kept in the art cache only: deleting that folder loses it.
