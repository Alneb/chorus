# Store and scanner

The database behind chorus: its conventions, its tables, and how a scan fills it. It is for contributors who change the
schema or a query.

chorus keeps everything in one SQLite file. `crates/chorus-store` is the only crate that talks SQL; it owns the schema,
the writer and the change log. Its methods take and return types of `chorus-domain`. The other crates reach it through
`chorus-services` ([Services](SERVICES.md), [Architecture](../ARCHITECTURE.md)).

## Migrations

The schema is in `crates/chorus-store/migrations`: `0001_schema.sql` and the numbered changes after
it. The server applies missing ones when it starts.

- **A released migration never changes.** sqlx compares checksums and refuses a database whose migration was edited. Add a
  new file with the next number instead.
- Prefer changes SQLite can make in place: new tables, indexes, triggers, and columns that are nullable or have a default.
  A changed key, `CHECK` or foreign key needs the table to be rebuilt.
- Renaming a table or dropping a column makes SQLite read every view again, and it can't read `album_front` then. For a
  rename set `PRAGMA legacy_alter_table` as `0007` does; to drop a column drop the view first and make it again (`0064`).
- A uniqueness rule that may change is a named `CREATE UNIQUE INDEX`, which can be dropped in one line.

After changing a query or the schema, run `bash docs/scripts/sqlx-prepare.sh` and commit `.sqlx/`. The compiler checks
queries against that folder, so building needs no database. The gate fails when it is stale.

## Conventions

- **Tables are `STRICT`**, so a string cannot end up in a number column.
- **Enums are text with a `CHECK`** of the names in `chorus-domain`. Tests insert every value, so a new variant without its
  schema change fails. A value that is read and not known is an error, never a default.
- **Open sets are checked in Rust**, such as the keys of settings and the scopes of a device.
- **Names are aliases.** Artists, releases, recordings and works have alias tables with exactly one primary name each and
  the source of every name. A scan never replaces a name a person set.
- **Credits are shared lists of parts**: artist, name as printed, join phrase. The same credit is stored once.
- **"One of several targets"** is a set of nullable foreign keys, of which a `CHECK` allows one. Cascades then work.
- **JSON columns** hold what is read and written whole. They are checked to be valid JSON.
- **Times are Unix milliseconds.** Release dates are partial: year, month, day.

### Ids

Every table has an integer row id, which never leaves the server. What a client can name also has a public UUIDv7. In Rust
these are the types `Id<T>` and `Uid<T>`, so mixing them up does not compile.

- **A merged-away id keeps working.** `redirect` names the survivor; the API answers `308`.
- **A deleted id stays known.** Triggers copy it into `retired_uid`, so that a deletion can still be told to clients.
- **`AUTOINCREMENT`** is used where a reused id would mislead: users, scrobble accounts and the change log.

## The writer

There is one connection that writes, a pool of 8 that read for what people ask, and one of 4 that read for the
background jobs. Readers never wait for the writer (WAL mode), and writers queue instead of failing. The reasons are in [ADR 0008](../adr/0008-single-writer-pool-and-offline-sqlx.md).

| Setting | Value |
|---|---|
| `journal_mode`, `synchronous` | `WAL`, `NORMAL` |
| `foreign_keys` | on |
| Busy timeout | 5 s |
| `mmap_size`, page cache | 256 MB, 16 MB per connection |

**The jobs read through connections of their own** (`behind`), so that no page waits for them. After days switched off
every job is due at once; with one pool for all, a read then waited up to 30 seconds.

**One writer makes "check, then write" safe.** Rules that no index can express rely on it: recognising a repeated listen
within a time window, and the version check of the queue.

### Changes

Whatever changes synced data is a method of `WriteTx`, which records a `Change` next to its SQL. `commit` writes the
changes into the log in the same transaction, once per entity, then wakes the event sockets. A transaction that is dropped
leaves nothing behind. [Sync](SYNC.md) describes the log.

## Tables

| Group | Main tables | Rebuilt by a scan |
|---|---|---|
| Accounts | `user`, `oidc_identity`, `session`, `device`, `api_key` | no |
| Settings | `server_setting`, `server_setting_lock`, `user_setting`, `device_setting`, `server_secret` | no |
| Artists | `artist`, `artist_alias`, `artist_credit`, `artist_credit_part`, `artist_relation` | yes, except edits |
| Albums | `release_group`, `release`, `release_alias`, `medium`, `track`, `label`, `release_label` | yes, except edits |
| Songs | `recording`, `recording_alias`, `recording_key`, `recording_relation`, `work`, `credit_role` | yes, except edits |
| Files | `library_dir`, `library_root`, `file`, `file_tags`, `copy`, `scan` | mostly: older versions of tags are not |
| Metadata | `source_record`, `source_link`, `claim`, `external_id`, `image`, `tag`, `genre`, `lyrics` | fetched again |
| Curation | `event`, `redirect`, `retired_uid`, `review_item`, `match_label`, `user_override`, `credit_rule`, `library_op` | no |
| Listening | `play`, `play_event`, `listen`, `listen_link`, `listen_link_block`, `listen_tombstone`, `mb_lookup` | no |
| Forwarding | `scrobble_account`, `outbox`, `sink_ack`, `sink_job` | no |
| Marks | `liked`, `star`, `rating`, `exclusion`, `bookmark`, `copy_preference`, `copy_rule` | no |
| Playlists | `playlist`, `playlist_entry`, `playlist_folder`, `playlist_member`, `playlist_file`, `playlist_deleted`, `playlist_on_lb`, `playlist_follow` | no |
| Queue | `play_queue`, `past_queue` | no |
| Streams and downloads | `download`, `album_save`, `suggestion`, `reviewer`, `review`, `artist_top`, `extractor_env` | no |
| Sync | `change` | no |

Back up the database together with `server.key`. Four views join what is read often: `album_front`, `release_year`,
`track_copy` and `track_genre`.

### Files and copies

- **`library_dir`** is a folder the server scans. **`file`** is a file in it, by its path relative to that folder. A file
  that disappeared is marked `missing_since`, not deleted.
- **`copy`** is a way to play a recording: `local`, `cached`, `remote` or `cd`. It holds the audio's properties and its
  `provenance` (rip, download, purchase, stream and so on), read from the folder it lies in.
- **A copy belongs to its recording.** Every track of that recording can play from it, the copy found on that very track
  first. The view `track_copy` expresses this.
- **`copy.pick_rank`** is a generated column with the default order: local first, then streams by who posted them (`poster`,
  [DISCOVERY](DISCOVERY.md#q3)), then lossless, bit depth, sample rate and bit rate. Everything that chooses a copy orders by it, before a person's [pins and rules](COPY-RULES.md).

### Labels

An album's page names its labels, and each opens the albums on it: `GET /api/labels/albums?name=`.

- **What is said stays a [claim](METADATA.md)** of the source on an edition. **`label`** holds each label once, and
  **`release_label`** the editions on it. Both are worked out from the claims, in the transaction that changes them, and
  at the first start for claims from before.
- **Why tables, and not a search in the claims:** a claim holds one spelling, and an edition can have claims of several
  sources that disagree. Finding a label's albums there would mean reading and weighing every edition's claims.
- **Spellings are joined by `label.key`:** the [name key](METADATA.md), so case, spaces, dots, dashes and "&" for "and"
  make no difference. Accents and the signs `+ # $ % =` do, and so does every word: "Quay" and "Quay Records" stay two
  labels, because no source here says that they are one. The label is shown in the spelling met first.
- **An album is on the labels of its edition in front,** or of the first other edition that names any. The album's page
  and the label's page read the same rule, so they agree.
- **A label is asked for by name** and has no public id. Clients keep each album's `labels` in their mirror and make the
  page from them, which works offline.
- Two labels of exactly one name are one here: Discogs tells them apart by a number, which is left out.

### Series

An album's page names the series it is in with its number there ("The Bootleg Series 5"), and each opens the library's
albums of it by their numbers: `GET /api/series/{id}`.

- **Only MusicBrainz tells them.** They come with the links of an album's own record, in the same request. An album looked
  up before that gets its series when its record is old and read again.
- **What is said stays a claim** on the album (`series`): name, number and the series' page in one value. **`series`** and
  **`release_group_series`** are worked out from it.
- **A series is known by its MusicBrainz id,** which is also its public id. It takes the name that was said last.
- Clients get an album's series with its information, so they are not in the mirror and need the server.

### Hidden, never deleted

Listens, likes and playlists point at recordings, and a disk that is away for a day must not erase them.

- A recording without a present copy is no longer *owned*, but it stays as long as anything names it: a listen, a like, a
  rating, a playlist entry, an edit.
- Its public id stays the same when its file returns.
- It is deleted only when nothing points at it.
- `hidden` is a curator's choice about a song. An album is hidden when all its songs are, and an artist when all their
  albums are.

### Curation

- **`event`** is the journal: who changed what, with evidence and an undo log of every row that was inserted, changed or
  deleted. Undoing replays the log backwards. A person's own marks are undone by setting the earlier value again, so that
  the services hear of it too.
- **Old entries of a person's own marks** are dropped once a day, 200 at a time: those older than a year that were undone,
  or whose mark has changed since. An entry that can still be undone stays however old it is, and so do the marks
  themselves, which have tables of their own. The library's history and playlists' histories are kept whole.
- **A merge** moves every row that names the merged entity. The tables are listed in `merge/refs.rs`, and a test compares the
  list with the schema's foreign keys. A new table that references a library entity fails that test until it is listed.
- **`user_override`** protects a field a person edited from being computed again.
- **`review_item`** holds the questions of the [review inbox](API-CURATION.md#reviews), **`match_label`** every decision, as
  data for judging the rules.

### Listens

- A listen never points at a recording. `listen_link` joins its text to one, so correcting a link corrects all listens with
  that text ([Scrobbles](SCROBBLES.md#links)).
- `outbox` has one row per listen and account. `sink_ack` is written in the transaction that marks it sent.
- Credentials in `scrobble_account` are sealed with a key derived from the server key.

### Playlists

- The database is the truth; the files in the playlist folder mirror it both ways. Formats are M3U8, XSPF, JSPF, NSP and
  CSV.
- A playlist is `static`, `smart` (made from rules, refreshed every 10 minutes), `external` or `generated`. Only a static
  one can be edited by hand; any can be copied.
- An external one with a row in `playlist_follow` is read again from its source and never edited here; `playlist_on_lb`
  says how a playlist stands that is kept at ListenBrainz
  ([Playlists at ListenBrainz](SINKS-IMPORTS.md#playlists-at-listenbrainz)).
- An entry points at a recording, or keeps what is known about a song that was not found.
- A deleted playlist is kept whole for 30 days. A deleted import is not imported again.
- When a user is erased, a trigger hands their shared playlists to another member
  ([Authentication](AUTH.md#disabling-and-deleting-an-account)).

## The scanner

A scan reads one library directory after the other and never writes to them. Progress is reported by stage:

| Stage | What happens |
|---|---|
| `walk` | Lists audio, lyrics and playlist files, and CUE sheets. Tools' hidden entries, such as `.stfolder`, are skipped |
| `diff` | Compares size and time with the index. An unchanged file is not read again |
| `read` | Reads tags in parallel and writes them in transactions of 256 files. An unreadable file is counted and logged |
| `identify` | Joins what is one song, album or artist, and opens a review where it is not sure ([Identity](IDENTITY.md)) |
| `sweep` | Marks files that were not seen as missing, and settles default editions |
| `relink` | Tries listens without a song again |

- A scan can only mark files of its own directory as missing. A folder it could not read keeps its files.
- A directory without any song, where the index has some, is taken for a disk that is not mounted. Its files are kept.
- A name that is not valid UTF-8 is skipped and counted.
- What the tags do not say is taken from the path: the file's name for the title, the folder's for the album.

What starts a scan is in [Curation](API-CURATION.md#scans).

### Raw tags

`file_tags` keeps every tag of a file, not only those chorus understands: each tag block, each value, the native names, and
pictures by their hash. A new version is stored whenever the tags differ from the last one.

The reader uses each format's own tags, because a common view would drop unknown fields. To check that on all formats:

1. Tag a FLAC file with a title, an ISRC, a cover and the made-up field `CHORUS_TEST_CUSTOM`.
2. Convert it with ffmpeg into MP3 (ID3v2.3, ID3v2.4), Ogg Vorbis, Opus and WavPack. Write an M4A with a tagger such as
   Picard, since ffmpeg uses other field names there.
3. Put the files into one folder and run:

```sh
CHORUS_TAGTEST_DIR=<folder> cargo test -p chorus-services --lib every_format_keeps_unknown_keys -- --ignored
```

### CUE sheets

An album in one long file becomes its songs when a CUE sheet divides it [G-060]: a `.cue` in the same folder that names the
file with several tracks, else a `CUESHEET` tag in the file.

- **The file stays one `file` row**, and each song is a `copy` of it with `segment_start_ms` and `segment_end_ms`. There is
  no copy of the whole. A song goes from its `INDEX 01` to the next one, or to the file's end.
- **Title, artist, number, ISRC, album, year and genre** come from the sheet, and from the file's tags where it says nothing.
  A sheet is UTF-8, or else Windows-1252.
- **The sheet is a `file` row of the kind `cue`**, so an unchanged one is not read again. An edited one updates the copies in
  their places; without it, the file is one song again. Songs that lose their copy keep plays, loves and playlist entries, as
  after a retag.
- **A sheet with a file for each track** changes nothing. One that is broken, names a missing file or goes past the file's
  end changes nothing either, and the scan reports it.
- **To play such a song**, `Transcoder::cut` in `chorus-services` cuts it out once as FLAC, exact to the sample, and keeps it
  with the transcodes. Ranges, transcodes, archives, waveforms and downloads all start from the cut (`song_file.rs`).
- **Loudness** is measured of each song's own part, and of the album from its songs. **AcoustID** is asked with the
  fingerprint of the song's part and the song's length.
- **Discs:** a sheet names its disc in `REM DISCNUMBER`, else the file's tags do. Several long files in one folder whose sheets
  name the same album and no disc, and begin with the same track number, are its discs in the order of their names. The same
  songs twice, such as an album as FLAC and as WAV, are one disc.
- **Lyrics files** in the same folder belong to the song they are called after: `03 - Title.lrc`, `Title.lrc` or
  `Artist - Title.lrc`, with a language as elsewhere (`Title.es.lrc`). One that could be of two songs is of none.
  Timed lyrics of the whole album, in a file called after the long one or in its tags, are divided as the sound is
  (`lyrics_file::part_of`): each song gets the lines that begin in its part.
- **Nothing changes the file** for one of its songs: the tag writer, the renamer and their undo refuse it.

## Trying it out

```sh
cargo build --release -p chorus-server
./target/release/chorusd --db /tmp/chorus.db scan --root /path/to/music
./target/release/chorusd --db /tmp/chorus.db stats
```

Speed on large libraries is in [Performance](PERF.md).

## Limitations

- Some tables have no writer yet: the videos of releases [G-057].
- Lyrics without times in the tags of a file that a CUE sheet divides, or in a lyrics file called after it, are of the whole
  album and given to none of its songs [G-060].
- Some comments in `0001_schema.sql` are out of date. They stay, because an edit would change the checksum [G-063].
