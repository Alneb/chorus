# The catalogue file

The optional local copy of Spotify's catalogue that chorus can look songs up in without asking a service: its format, how
to decode it, and how to search it. For administrators who prepare one, and for developers.

[Data files](DATA-FILES.md) tells how to make one. Start the server with `--catalogue FILE` to use it. It gives ISRCs, barcodes, album and artist data, artists' genres,
popularity and pictures. How a match is decided is in [Metadata](METADATA.md); what discovery does with it is in
[Discovery](DISCOVERY.md).

| Script | Does |
|---|---|
| `docs/scripts/catalogue-prepare.py` | Builds the file from the dataset |
| `docs/scripts/catalogue-bench.py` | Measures how long lookups take |
| `docs/scripts/catalogue-link-cases.py` | Makes the matching test cases |

The reader is `chorus_metadata_sources::catalogue`.

## 1. The file

- One SQLite file, named `catalogue-<month>-pop<N>.db`: the month of the snapshot and the lowest popularity kept.
- It is opened read-only and never changed. A new snapshot or a new rule means a new file.
- The file with popularity from 1 also holds *rescued* tracks: popularity 0, but on an album released within the
  snapshot's months by an artist with popularity 20 or more.
- Rowids are the keys inside the file and mean nothing in another one. chorus stores the **Spotify id** outside it, in
  `source_link`.
- A file that is missing or has another schema version than 2 is logged, and the source stays off.

## 2. Core tables

| Table | Columns | Indexes |
|---|---|---|
| `track` | `rowid`, `sp_id`, `isrc`, `name`, `name_key`, `duration_ms`, `album`, `disc`, `number`, `popularity`, `explicit` | `isrc`; `sp_id`, unique; `album` |
| `album` | `rowid`, `sp_id`, `upc`, `name`, `name_key`, `type`, `release_date`, `date_precision`, `total_tracks`, `label`, `popularity` | `upc`; `sp_id`, unique; `label` |
| `artist` | `rowid`, `sp_id`, `name`, `name_key`, `popularity`, `followers` | `sp_id`, unique; `name_key` |
| `track_artist` | `track`, `artist`, `position` (0 is the main artist) | `(track, position)`; `artist` |
| `artist_genre` | `artist`, `genre` | `(artist, genre)`; `genre` |
| `album_type`, `label`, `genre` | `code`, `name` | `name`, unique |
| `track_fts` | FTS5 without content: `title` and `artist` hold the name keys of the track and its main artist | |

`name_key` is `chorus_domain::key::NameKey`, in its artist form for artists and its text form for the rest. A query must be
made into a key by the same rules ([Metadata §6.1](METADATA.md)).

## 3. Encodings and how to decode them

A value that doesn't fit its encoding is kept as text, so a reader checks the SQLite type first. `meta.check_verbatim_*`
counts them.

| Column | Stored as | Decode | Encode a query |
|---|---|---|---|
| `sp_id` | 16-byte blob | Big-endian integer to base 62 (`0-9a-zA-Z`), padded with `0` to 22 characters | The reverse; an id of another length is queried as text |
| `track.isrc` | Integer | Base 36 (`0-9A-Z`), padded with `0` to 12 characters | Upper-case first; text unless it is 12 letters and digits |
| `album.upc` | Integer | The decimal digits without the leading `1` | `1` followed by the 1 to 17 digits; else text |
| `album.release_date` | Integer `YYYYMMDD` | `date_precision` 0 is a year, 1 a month, 2 a day | Ranges compare as integers |
| `album.type`, `album.label`, `artist_genre.genre` | Code | Join the dictionary table | Look the name up once |

`meta.encoding.*` holds the same rules. The functions `sp_id_decode`, `isrc_decode`, `upc_decode` and `date_encode` of
the prepare script are the reference.

## 4. The merged extras

These tables are present when the file was prepared with the extras, which is the default. `meta.extras` lists them.

| Table | Holds |
|---|---|
| `feature` | Audio features by track: `danceability`, `energy`, `speechiness`, `acousticness`, `instrumentalness`, `liveness` and `valence` (divide by 1e9), `loudness` in dB and `tempo` in BPM (divide by 1e6), `key` (0 to 11, −1 for none), `mode` (1 major, 0 minor), `time_signature` |
| `track_info` | `languages` (comma-separated; `zxx` for no words), `has_lyrics`, `original_title`, `version_title` |
| `role`, `track_role` | Credited roles in order. `artist` is a rowid, or null with the text `sp_id` for an artist who isn't in the file |
| `artist_album` | Which albums an artist is on, with `appears_on` for compilations and guest parts |
| `image_head`, `image`, `image_raw`, `image_url` | Pictures of albums (`kind` 0) and artists (`kind` 1) |

A picture's address is `https://i.scdn.co/image/`, then `image_head.head`, then `image.id` in hexadecimal, for each bit set
in `image.heads`. `image_raw` holds a prefix and a hash, `image_url` a whole address. See [Cover art](COVER-ART.md).

## 5. `meta`

Text by key. A reader checks these:

| Key | Meaning |
|---|---|
| `schema_version` | 2 |
| `tier_min_popularity` | The lowest popularity kept |
| `snapshot_from`, `snapshot_to`, `dataset_revision` | Which data it was made from |
| `count_*`, `count_rescued`, `rescue_rule` | How much is in it, and the rescue rule |
| `check_*` | Consistency checks; 0 except `tracks_without_isrc` and `verbatim_*` |
| `name_key_fixture_sha256` | The version of the name-key rules. When it differs from chorus's, prepare the file again |
| `extras` | The merged extras |

A file prepared before December 2026 has an empty key for artists whose name has no letter or number. They aren't found
in it.

## 6. Searching it

| Lookup | Path | Typical time, warm |
|---|---|---:|
| By ISRC, Spotify id or UPC | An index seek | under 0.1 ms |
| By title and artist | The artist's key, then the artist's tracks whose key holds every word of the title | 0.5 ms |
| By title and artist, an artist from 1,000 credited tracks | `track_fts` first; the way above when it knows none | 1 s with nothing in memory |
| By title and artist, unknown or huge artist | `track_fts` without `ORDER BY rank` | 1 ms, 17 ms at worst |

- At most 200 candidates are read, the most popular first. Of several that fit, the track on our album is taken: a
  compilation is sometimes the better known.
- An artist is huge from 20,000 credited tracks ("Various Artists").
- `track_fts` knows only the first artist of a track. **Why it is asked first from 1,000 tracks:** each track read is a
  place of its own on the disk. Mozart's took 26 s on a busy server.
- A song's first three artists are tried in turn, and either name of a title in two scripts.
- Never sort the full-text matches by `rank`: that scores every match, and a common word then takes seconds.
- The first lookups after a start read from disk and take ten to a hundred times longer.

## 7. What the rows mean

- **One recording, many tracks.** A recording is listed on its album, on compilations and on re-uploads, often under one
  ISRC, sometimes under several.
- **Popularity lags.** A rescued track has popularity 0 because it was new, not because nobody plays it.
- **The file ends with its snapshot.** What was released later is absent.

## 8. Matching caveats

- **ISRC first.** A shared ISRC links a recording, unless the lengths are far apart. When several tracks have it, the one
  on the same album is preferred. Without an ISRC the best match by title, artist and length is taken.
- **How often it is right.** Measured in December 2026 on a real library with about 8,000 linked songs. Of the links by
  title and artist whose ISRC could be compared with one from the tags or MusicBrainz, 96 % had the same. The other 4 %
  were the same songs under another issue's ISRC, all within 7 s in length. None of those checked was another song. 99.8 % of all links
  are within 3 s in length. "Remastered" in one name and not in the other is the usual difference (4 % of the links by
  title), and it is not held against a match.
- **Band members.** Some albums credit each member instead of, or beside, the band; Camel's *Breathless* does. chorus
  accepts that when it knows who the members are.
- **Part numbers.** Services write "Pt. I" and "Part 1" for the same thing.
