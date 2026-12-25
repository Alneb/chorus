# Tags and files

How chorus writes tags into your music files and moves files into folders by rules, always with a preview, an explicit
apply and an undo. For administrators who tidy a library, and for developers.

Both features need the scope `curate`. Neither runs by itself: nothing is written or moved until a person applies a
preview. In read-only mode both answer 409, and turning the mode on stops a run in progress.

In the web app both are under Tidy up → Files. The edit page of an album or song also offers "Tags in the files".

## The database and the file

- The scanner reads tags; it never writes them. An [edit in chorus](MANUAL-EDITS.md) changes the database only.
- A tag write copies what the library knows, or values you type, into the chosen files.
- After a write the files are scanned again, so the tags and the library agree.

## The mapping

Tags are written in the format the file already uses, with the names MusicBrainz Picard uses.

| Format | Files |
|---|---|
| ID3v2.4 | MP3, WAV, AIFF |
| Vorbis comments | FLAC, Ogg Vorbis, Opus |
| MP4 atoms | M4A |
| APEv2 | Monkey's Audio, WavPack, Musepack |

Other files are refused. "Filled by Library" says whether chorus can take the value from the library;
the other fields are written only with values you type.

| Field | ID3v2.4 | Vorbis | MP4 | APEv2 | Filled by Library |
|---|---|---|---|---|---|
| `title` | `TIT2` | `TITLE` | `©nam` | `Title` | yes |
| `artist` | `TPE1` | `ARTIST` | `©ART` | `Artist` | yes |
| `artists` | `TXXX:ARTISTS` | `ARTISTS` | `ARTISTS` | `ARTISTS` | yes |
| `album` | `TALB` | `ALBUM` | `©alb` | `Album` | yes |
| `album_artist` | `TPE2` | `ALBUMARTIST` | `aART` | `Album Artist` | yes |
| `track_number` | `TRCK` | `TRACKNUMBER` | `trkn` | `Track` | yes |
| `disc_number` | `TPOS` | `DISCNUMBER` | `disk` | `Disc` | on albums of several discs |
| `track_total`, `disc_total` | in `TRCK`, `TPOS` | `TRACKTOTAL`, `DISCTOTAL` | in `trkn`, `disk` | in `Track`, `Disc` | no |
| `disc_subtitle` | `TSST` | `DISCSUBTITLE` | `DISCSUBTITLE` | `DISCSUBTITLE` | yes |
| `date` | `TDRC` | `DATE` | `©day` | `Year` | yes |
| `original_date` | `TDOR` | `ORIGINALDATE` | `ORIGINALDATE` | `ORIGINALDATE` | yes |
| `original_year` | `TXXX:originalyear` | `ORIGINALYEAR` | `originalyear` | `ORIGINALYEAR` | no |
| `release_type` | `TXXX:MusicBrainz Album Type` | `RELEASETYPE` | `MusicBrainz Album Type` | `MUSICBRAINZ_ALBUMTYPE` | yes |
| `release_status` | `TXXX:MusicBrainz Album Status` | `RELEASESTATUS` | `MusicBrainz Album Status` | `MUSICBRAINZ_ALBUMSTATUS` | yes |
| `release_country` | `TXXX:MusicBrainz Album Release Country` | `RELEASECOUNTRY` | `MusicBrainz Album Release Country` | `RELEASECOUNTRY` | yes |
| `media` | `TMED` | `MEDIA` | `MEDIA` | `MEDIA` | yes |
| `label` | `TPUB` | `LABEL` | `LABEL` | `LABEL` | yes |
| `catalog_number` | `TXXX:CATALOGNUMBER` | `CATALOGNUMBER` | `CATALOGNUMBER` | `CATALOGNUMBER` | yes |
| `barcode` | `TXXX:BARCODE` | `BARCODE` | `BARCODE` | `BARCODE` | yes |
| `isrc` | `TSRC` | `ISRC` | `ISRC` | `ISRC` | yes |
| `genre` | `TCON` | `GENRE` | `©gen` | `Genre` | yes |
| `recording_mbid` | `UFID:http://musicbrainz.org` | `MUSICBRAINZ_TRACKID` | `MusicBrainz Track Id` | `MUSICBRAINZ_TRACKID` | yes |
| `release_mbid` | `TXXX:MusicBrainz Album Id` | `MUSICBRAINZ_ALBUMID` | `MusicBrainz Album Id` | `MUSICBRAINZ_ALBUMID` | yes |
| `release_group_mbid` | `TXXX:MusicBrainz Release Group Id` | `MUSICBRAINZ_RELEASEGROUPID` | `MusicBrainz Release Group Id` | `MUSICBRAINZ_RELEASEGROUPID` | yes |
| `artist_mbids` | `TXXX:MusicBrainz Artist Id` | `MUSICBRAINZ_ARTISTID` | `MusicBrainz Artist Id` | `MUSICBRAINZ_ARTISTID` | yes |
| `album_artist_mbids` | `TXXX:MusicBrainz Album Artist Id` | `MUSICBRAINZ_ALBUMARTISTID` | `MusicBrainz Album Artist Id` | `MUSICBRAINZ_ALBUMARTISTID` | yes |
| `composer` | `TCOM` | `COMPOSER` | `©wrt` | `Composer` | yes |
| `lyricist` | `TEXT` | `LYRICIST` | `LYRICIST` | `LYRICIST` | yes |
| `conductor` | `TPE3` | `CONDUCTOR` | `CONDUCTOR` | `CONDUCTOR` | yes |
| `remixer` | `TPE4` | `REMIXER` | `REMIXER` | `MixArtist` | yes |
| `producer`, `arranger`, `engineer` | in `TIPL`: `producer`, `arranger`, `engineer` | `PRODUCER`, `ARRANGER`, `ENGINEER` | `PRODUCER`, `ARRANGER`, `ENGINEER` | `PRODUCER`, `ARRANGER`, `ENGINEER` | yes |
| `mixer`, `dj_mixer` | in `TIPL`: `mix`, `DJ-mix` | `MIXER`, `DJMIXER` | `MIXER`, `DJMIXER` | `MIXER`, `DJMIXER` | yes |
| `track_gain`, `track_peak` | `TXXX:REPLAYGAIN_TRACK_GAIN`, `…_PEAK` | `REPLAYGAIN_TRACK_GAIN`, `…_PEAK` | `replaygain_track_gain`, `…_peak` | `REPLAYGAIN_TRACK_GAIN`, `…_PEAK` | once measured |
| `album_gain`, `album_peak` | `TXXX:REPLAYGAIN_ALBUM_GAIN`, `…_PEAK` | `REPLAYGAIN_ALBUM_GAIN`, `…_PEAK` | `replaygain_album_gain`, `…_peak` | `REPLAYGAIN_ALBUM_GAIN`, `…_PEAK` | once the whole album is measured |
| `cover` | `APIC` | `METADATA_BLOCK_PICTURE`, in FLAC a picture block | `covr` | `Cover Art (Front)` | yes, when chosen; it can't be typed |
| `chorus_recording` | `TXXX:CHORUS_RECORDING_ID` | `CHORUS_RECORDING_ID` | `org.chorus:recording_id` | `CHORUS_RECORDING_ID` | yes, when chosen; it can't be typed |

These can be typed but are not filled from the library: the sort names, `script`, `language`,
`grouping`, `mood`, `bpm`, `key`, `compilation`, `comment`, `copyright`,
`encoded_by`, `track_mbid` and `work_mbids`. `TagField` in `chorus-domain` is the complete list.

Without a choice of fields, a write covers `title`, `artist`, `album`, `album_artist`, `track_number`, `disc_number` and
`date`.

### Files with an APE tag

- A file may name the album artist `ALBUMARTIST`, the date `DATE`, the release type `RELEASETYPE` and its status
  `RELEASESTATUS`. chorus reads both names and writes under the one that is there. When both are there and differ, the
  field is refused.
- Capitals don't count in the names. Several values are kept as several values. An item keeps its place in the tag and the spelling of its name.
- These files can also have an ID3v1 or ID3v2 tag. **The APE tag counts**: chorus shows its fields and writes only into
  it. The ID3 tags stay as they are, even where they then say something else.
- A file that has only an ID3 tag is refused, because a new APE tag would hide it. So is a change that would empty the
  APE tag of a file with an ID3 tag, because the old ID3 fields would show again.
- A file is refused when its APE tag can't be written back whole, for example when it has two items of one name. So is a
  tag or an item that is marked read-only.
- The tag holds one picture of each kind. `Cover Art (Front)` is refused when something that is no picture has that name.

### Who did what

A scan reads the people a file names besides its artists: composer, lyricist, writer, arranger, producer, engineer,
mixer, DJ mixer, remixer and conductor. They show on the song's page, and the library can write them into its other
files. When a file says nothing about a role but another file of the same song does, that credit stays.

After the update that brought this, the next scan reads the files that seem to name somebody once more, although they
haven't changed.

### Covers

The album's own cover, the one chorus shows for that edition, goes in as the front cover. Another edition's cover is
never used. A file that holds any picture keeps it and gets no other, unless `replace_cover` is asked. Then the cover
takes the place of the file's front picture, or of its only one; its other pictures, and the kind and description of the
replaced one, stay. A file with several pictures of which none is the front is left alone, and
the preview says so; so is an MP3 that has the album's cover already, beside the picture it would replace. In an MP4
file, which doesn't say what its pictures are, the first one counts as the front.

JPEG and PNG up to 8 MiB are written as they are. Another kind, or a larger picture, becomes a JPEG with sides of at most
1,500 pixels. A plan names the picture by the hash of its bytes; if the album shows another cover by the time the file is
written, that file is left alone. Undo takes the picture out again, or puts the old one back.

The old picture is kept, byte for byte, before its file is written: in `replaced/` in the art cache's directory, each
picture once. The cache's size limit and **Empty** don't touch it. If you delete that directory, those writes can't be
taken back: the undo leaves the file alone and says why.

## Writing a file safely

Each file is written on its own, in this order. A failure at any step leaves the original as it was.

1. The file must still be the one in the preview: the same size, time and raw tags.
2. The file and its folder must be writable, and 16 MiB must stay free on the disk.
3. A hidden copy is made beside it, and only the planned fields change there.
4. The copy is read back. The planned fields must hold the new values; every other tag, the pictures and the encoded
   audio must be the same as before. In a file with an APE tag, every byte outside that tag must be the same: `ffmpeg`
   counts the tag of a Monkey's Audio file as part of its sound, so its checksum can't tell.
5. The original is checked once more. The copy is flushed to disk and takes its place in one step.

The file keeps its owner and permissions. Its modification time changes, which is how other programs notice the write.
4 KiB of padding is kept, except in APE tags, so a later small change is cheap.

### A minimal diff

chorus edits the file's own tag structure rather than a generic one, because a generic structure drops what it has no
name for. Fields that you don't write stay exactly as they were, including ones chorus doesn't know.

## The journal and undo

A tag write or a move is an operation with one entry per file, kept in `library_op` and `library_op_item`.

| Operation state | Meaning |
|---|---|
| `planned` | A preview. Forgotten after 24 hours |
| `running` | Being applied |
| `done` | Finished; single files may have failed |
| `stopped` | Ended early: read-only mode was turned on, or the server stopped |

| File state | Meaning |
|---|---|
| `planned` | Will change |
| `unchanged` | Already as wanted |
| `refused` | Can't be done; the reason is given |
| `done`, `failed` | The result |

- Applying needs the preview's `plan_hash`, so exactly what you saw is what happens.
- The old values are stored with the operation. Undo writes them back or moves the files back.
- Undo is all or nothing: it is refused when any of the files has changed since in what the operation wrote.
- A tag write can also be taken back in some of its files. The others keep what was written, and can be taken back later.
- Undo is an operation itself and shows in the list.
- An operation that was running when the server stopped is closed as `stopped` at the next start. What it had done can be
  undone.

## From the server's shell

`chorusd tags` does the same as the web app, with the same preview, journal and undo. Files are named by where they lie:
songs or whole folders of the library.

```sh
chorusd tags show /music/Burial/Untrue --fields title,genre
chorusd tags preview /music/Burial/Untrue                       # what the library knows
chorusd tags preview /music/Burial/Untrue --set genre=Dubstep   # one value for every file
chorusd tags preview /music/Burial/Untrue --fields cover --replace-cover   # over the pictures they have
chorusd tags apply ID
chorusd tags undo ID
```

| Command | Does |
|---|---|
| `show PATH…` | Prints what the files hold now, up to 300 of them. `--fields` names the tags |
| `preview PATH…` | Says what would change and prints an id. `--fields a,b` writes these from the library, `--set tag=value` a value of yours; an empty one takes the tag out |
| `apply ID` | Writes the preview, scans the library and prints how each file went |
| `undo ID` | Takes a write back. `--file N` does it in one file, by its number in `log` |
| `list`, `log ID` | The newest 50 writes, and one of them file by file |

- `--db` must name the server's database, `--art-cache` its art cache if that isn't beside it. Run it as the user the
  server runs as, so the files keep an owner that the server can work with.
- It works while the server runs. It waits for nobody: while another change to the files is under way, it is refused.
- When it is cut off, its log is closed at the server's next start, and what it had written can be undone.

## Moves

A move brings files to the place that the rules give them. It never overwrites a file, and a file never leaves its own
library directory.

A move runs in the scanner's turn, so it can't be applied during a scan. Afterwards the library is scanned. The songs keep
their plays, marks, playlist entries and edits. Playlist files that chorus writes itself are brought up to date; playlist
files that you imported are never rewritten.

### What goes with a song

- Its lyrics beside it: `song.lrc`, `song.en.lrc`, `song.txt`.
- When every song of a folder goes to one place, the folder's pictures (`jpg`, `jpeg`, `png`, `webp`, `gif`, `bmp`) and
  documents (`log`, `nfo`, `pdf`, `accurip`, `md5`) go too. This includes those above disc folders (`CD1`, `CD2`).
- What stays behind is named in the preview. Folders left empty are removed, but never a library directory.

### Files that exchange names

When files would take each other's names, one of them steps aside first, to a name such as `Song (moving 1a2b3c4d5e6f).flac`
in its folder, and goes to its own place afterwards. The preview and the log show it as two moves. If something stops it in
between, the song plays on under that name; an undo or the next move puts it right. Songs with lyrics beside them don't
exchange names, because the lyrics would lie in each other's way.

### Refusals

A file is refused, with the reason, when:

- it changed, is missing, or its name is not valid text;
- it belongs to no song, holds several songs, or a CUE sheet names it;
- the target exists already, or is held for a song whose file is missing;
- two files would get the same name, also when only the letter case differs;
- the rule needs a fact that the song doesn't have;
- the new name is longer than 255 bytes;
- a folder can't be written, a file stands where a folder is needed, or another disk has no room;
- lyrics already lie where the song's lyrics would go;
- a rule says `as downloads` and the downloads folder is in another library directory.

## Path templates

The rules say where each file belongs. An administrator edits them in the web app or through the server setting
`path_rules`. The first rule whose condition is true decides. A file that no rule matches stays.

```text
characters keep
when downloaded:
  as downloads
when root in ["Spotify", "YTMusic"]:
  path {root}/Tracks/{filed_under}/[\[{year}\] ]{album}/{album} - {filed_under} - [{track} - ]{title}
when always:
  keep
```

These are the default rules. `keep` leaves the file where it is.

| Line | Meaning |
|---|---|
| `characters keep` or `characters change` | At the top, once. Whether characters that some systems refuse are kept or changed (§Characters). Default `keep` |
| `when <condition>:` | Starts a rule |
| `keep` | The file stays |
| `as downloads` | Where a download of this song would go (§Downloads) |
| `path <pattern>` | A name pattern (§Name patterns) |
| `# …` | A comment |

| Condition | True when |
|---|---|
| `always` | Always |
| `root is "A"`, `root in ["A", "B"]` | The first folder below the library directory is that one |
| `type is album` | The album's type: `album`, `single`, `ep`, `live`, `soundtrack` and so on |
| `codec is flac` | The file's codec |
| `path has "text"` | The current path contains the text |
| `compilation`, `multi_disc`, `downloaded` | The album is a compilation, has several discs, or the file was downloaded by chorus |

Conditions combine with `not`, `and`, `or` and parentheses. The rules are 8,000 characters at most.

Up to 20 sets of rules can be kept under a name, in the server setting `path_rule_sets`. `GET /api/moves/rules` lists them
to whoever may move files. A set does nothing until its rules are previewed, or made the ones in force.

## Name patterns

| Field | Value |
|---|---|
| `title`, `artist`, `album`, `albumartist` | As the library has them |
| `track`, `disc` | Numbers. `{track:02}` pads with zeros. `disc` is empty on an album of one disc |
| `year`, `original_year` | Of the edition, and of the first edition |
| `genre`, `composer`, `type`, `codec`, `media`, `disc_title` | As the library has them |
| `source` | The service a download came from |
| `root` | The first folder below the library directory |
| `filed_under` | The album artist; for a soundtrack, its first composer |

- A text can be written another way: `{albumartist:first}` is the letter it is sorted under (`B` for The Beatles, `O`
  for Ólafur, `#` for a digit or a sign), `:sort` puts the article last (`Beatles, The`), `:lower` and `:upper` change
  the letters' case.
- `[…]` is left out when a field inside it is empty.
- `\` before a bracket or brace writes the character itself.
- `/` starts a folder; at most six.
- `{title}` must be in the pattern, outside `[…]`.
- A pattern is 300 characters at most. A folder's name is cut at 80 characters and a file's at 72.

Example: `{source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}`.

## Characters

A `/` inside a name never makes a folder. With `characters change`, a name is made safe for every system:

| Character | Becomes |
|---|---|
| `/`, `\`, `:`, `\|` | `-` |
| `<`, `>` | `(`, `)` |
| `"` | `’` |
| `?`, `*` | nothing |

Names that Windows reserves and names ending in a dot are changed too.

## Downloads

Downloads are named by one pattern of the same kind, set in the server settings ([Settings](SETTINGS.md)). They always use
safe characters. The rule `as downloads` gives other files the same names.

## Files that could go

`GET /api/library/spare` lists the lossy files whose song is here in a lossless file too, folder by folder, with the
room they take. A file is left out when its length differs from the lossless one by more than three seconds, or when
somebody pinned it for a song or in a playlist. chorus deletes none of them: whoever does it deletes them on disk, and
the next scan finds them gone; loves, playlists and listens belong to the song and stay.

## Files without tags

A file whose tags name no artist, or no title, is looked up in the background, 25 files per pass. An artist that the tags
do name is believed, and only a song of that artist is proposed. Placeholders such as "Track 03" and
"Unknown Artist" count as no tag. What is found becomes a question in Tidy up ("Is your file this song?") that shows the
tags a yes writes. **Nothing is written before that yes.** Then the change goes the way of every other: planned, logged
and undone as described above. In a read-only library no file is looked up.

A name is read as people and programs write them: "05 - Song", "2-05 Song", "B2 - Song" from a record's side, "Artist -
Album - 05 - Song", "Song [video id]" as yt-dlp names it, "Song (320 kbps)", "Song (1)", with or without a folder for
each disc. Where it can be read in two ways, both are asked about; so is "Song - Artist", unless a folder names another
artist.

The sources are asked in this order, and later ones only when the ones before know nothing:

1. The local catalogue and MusicBrainz, by the song's and the artist's name as the file and its folders give them.
2. With `--identify-untagged`, AcoustID by the sound (needs a key and `--fpcalc`). The song it names is then read from MusicBrainz and the catalogue.
3. With `--identify-untagged`, Discogs (needs a token): whether the album whose folder the file is in has the song.

`--identify-untagged` is off by default, because AcoustID is then sent the fingerprints of such files, and Discogs the
artist and album in their folders' names, without a person asking.

**What counts as an answer.** By name: the same artists, title and version, and a length within 2 seconds. By sound: a
score of at least 0.9 when the file's name says the same song, 0.95 when it says nothing; none when it says another.

**Who wins each field:**

| Field | Value |
|---|---|
| Title, artist | MusicBrainz's, then the catalogue's. Where only Discogs vouches for the song, the file's own words |
| Album, its artist | Only an album that the folder (or tag) names and a source has the song on |
| Date | With the album, when all who tell one agree |
| Track and disc number | With the album: the number in the file's name, unless the sources tell another; else theirs, when they agree |
| MusicBrainz id | When a single recording fits |
| ISRC | When MusicBrainz and the catalogue both have it |

- If two answers are different songs, nothing is proposed.
- A field that the file already has is never proposed. If somebody filled one in before the yes, the yes is refused.
- Each file is asked about once. One that nobody knows is due again after a week, then after twice as long each time. A
  file that was changed or moved, or a new source, makes it a new question.
- A "no" is remembered.

`crates/chorus-metadata/src/rules/untagged.rs` holds the rule, `crates/chorus-services/src/metadata/untagged.rs` asks.

## API

| Route | Does |
|---|---|
| `POST /api/file-tags` | What the files of `of` and `also` hold in `fields` now, up to 300 files |
| `GET /api/tag-writes` | The newest 50 operations |
| `POST /api/tag-writes` | A preview: `of` and `also` name what to write; then `fields`, `set` with values typed for all of them, or `each` with values typed for each file. Up to 2,000 files |
| `GET /api/tag-writes/{id}?after=` | One operation with its files, 200 a page |
| `POST /api/tag-writes/{id}/apply` | Applies it: `{"plan_hash"}`. Answers 202 |
| `POST /api/tag-writes/{id}/undo` | Takes it back. Answers 202 |
| `POST /api/tag-writes/{id}/undo-files` | Takes it back in some files: `{"files": [seq, …]}`. Answers 202 |
| `GET /api/moves`, `POST /api/moves` | The same for moves. `of` empty means the whole library; `rules` tries rules without saving them. Up to 200,000 files |
| `GET /api/moves/{id}?state=&after=` | One move, by state |
| `POST /api/moves/{id}/apply`, `…/undo` | As above |
| `GET /api/moves/rules` | The saved rules and the default |
| `POST /api/moves/rules/check` | Checks rules: the line and what is wrong with it |

The full request and answer bodies are in the [OpenAPI description](../api/openapi.json).

## Limitations

- A file with an APE tag that was scanned before chorus read the pictures in such tags shows its cover only once the file
  is read again, for example after a tag is written.
- A proposal for a file without tags holds no cover and no genre [G-134]. Once it is accepted, chorus shows those the
  sources have of the song and its album; they aren't written into the file.
- Performers with their instruments are neither read nor written, and an MP4 file's arranger is written but not read.
- The undo of a move can't be limited to some of its files.
- The terminal app has no screens for tags or moves [G-198].
