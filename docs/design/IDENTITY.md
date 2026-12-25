# Identity

How chorus decides which files, streams and names are the same song, the same album or the same artist, and how such a
decision is undone. For developers, and for curators who want to know why two things were or weren't merged.

The rules live in `chorus_domain::identity` and are pure functions. The store applies them.

## 1. The model

| Layer | Is | Example |
|---|---|---|
| Artist | A person or group, with any number of aliases | One artist known as "The Beatles" and "Beatles" |
| Credit | How an artist is printed: parts, each with a name and a joining text | "Burial & Four Tet" |
| Album (`release_group`) | The work as people speak of it | *Red* |
| Edition (`release`) | One publication of an album | The 1974 LP, the 2009 reissue |
| Medium, track | A disc, and a place on it with the title, number and credit as printed | Disc 1, track 3 |
| Recording | One performance in one version. What people call a song | The studio take of "Starless" |
| Copy | One way to hear a recording: a file or a stream | A FLAC file, a YouTube Music stream |
| File | A file on disk | |

**A copy belongs to a recording, not to a track.** A single and its album hold the same recording, so they play the same
file. There is one download, one like and one play count, wherever the song stands. `copy.track_id` only says where the
file was found.

**A version that differs is another recording.** A live take, a remix or an edit has its own copies, plays and marks.
A remaster is the same recording.

The view `track_copy` gives every track the copies of its recording. A copy found on that very track goes before others of
its kind.

### Songs an edition lists

An edition's track list can name songs that no file was found for on that edition. When the library has the recording,
from another edition or a single, the edition shows the song and plays that copy. Such a track has `track.listed = 1`. It
is made when the first artist, title and version are the same and the lengths differ by at most 3 s, and only when every
numbered song of the edition stands where the list has it. It goes when nothing plays the song any more, or when a file
takes its place.

### Streamed songs without an album

YouTube and SoundCloud name no album, so such a song is filed as a single of its own. When the listens linked to it, or
the playlists it is in, name one, it goes there (`crates/chorus-store/src/heard_album.rs`), without a question to any
service:

- Only listens that a person, an id or a provider's sure answer linked count, and only when their text has the song's
  artist, title and version. Plays from chorus itself don't count: they repeat its own name for the album.
- Most of them must name one album: at least two, or one and a playlist entry. Without listens, most of the entries.
- It is never a collection, a concert, a single or an album called like the song.
- An album of that artist that is here is used, unless it has the song already or its kept list lacks it. A new album is
  made only for a name that no other artist's songs are said to be on, and only when two listens or playlist entries
  name it, counted over all the songs that would go there.
- The move is one event in the journal and can be undone. A song somebody moved, or whose move they undid, is left
  alone. When its provider names an album afterwards, the song goes there.

## 2. Versions and related recordings

A recording's version is one of `original`, `live`, `edit`, `remix`, `demo`, `re_recording`, `acoustic`, `instrumental`,
`a_cappella`, `karaoke`, `dj_mix`, `other`, `cover` and `unknown`. It is read from the title and can be
[set by hand](MANUAL-EDITS.md).

`recording_relation` links recordings that are related but not the same:

| Kind | Meaning |
|---|---|
| `version_of` | Another version of the same song by the same artist |
| `medley_of` | A track that holds several songs in one |
| `edit_of`, `remix_of`, `instrumental_of`, `a_cappella_of`, `karaoke_of` | Made from the other recording |
| `samples`, `dj_mix_of`, `mashup_of` | Uses the other recording |

`version_of` is also found by name, with or without the album's name in the title, and by a shared work of the same artist
at MusicBrainz. Titles that many songs have, such as "Intro", are left out.

## 3. When two recordings are one

The rules are tried in this order. The first that applies decides.

| Situation | Decision |
|---|---|
| Both have a MusicBrainz id, and the ids differ | Two |
| The same MusicBrainz id (in both tags, or in one tag and found for the other), or the same ISRC with lengths at most 15 s apart | One |
| Different artists, titles or versions | Two |
| On one edition, one title with that album's name behind it ("Song - Hall Sessions Volume 1"), within 2 s | One |
| Two numbered places on one edition | Two |
| A song on an album, and on that album in other takes ("(Instrumentals)", "(Remixes)") | Two |
| The same place on the same edition, within 15 s | One |
| Lengths within 2 s | One; a question when both have ISRCs that differ and no remaster or compilation explains it |
| Lengths within 5 s, on albums of one name, or one is only on compilations or on a single of its own name | One, unless their ISRCs differ |
| Lengths within 5 s otherwise | A question |
| Further apart | Two |
| A length is unknown | One on albums of one name; two on others; a question when no album is known |

- A concert recording is never merged by name with one that isn't from a concert. Lengths within 2 s make it a question.
  Of two songs without a length on one concert album, it doesn't matter which name says "(Live)".
- A guest named in only one of the two titles or credits doesn't keep them apart when the lengths are within 2 s. Two
  different guests do. A guest goes by every name that is known for them, and "Song (with B)" is "Song" when its credit
  names B: "(With You)" stays a title.
- "Bigfoot" and "Big Foot" are one title when the lengths are within 2 s.
- **Uploads that name no album:** uploads of one artist and title are one song when their lengths are within 5 s. One
  without a length joins the song that is there.
- **What an upload is called:** the text looked for, else the channel, tells the artist from the song in "X - Y". A track's
  number ("04 - Song", "1 - 02 Song") is nobody's name: the song is then by who was looked for or by the channel. YouTube's
  own channels ("Somebody - Topic") give the artist's name. Songs read otherwise before are read again every hour.

## 4. Albums and their editions

| Situation | Decision |
|---|---|
| The same MusicBrainz release-group id | One album |
| Two different ids | Two albums |
| The same album artists and title, and shared recordings or an edition word ("Deluxe", "Remastered") | One album |
| Only the guests in the credit differ, or what a shop prints behind the title ("- EP", "(Original Soundtrack)") | One album when they share more than half of the larger one's songs, or, with equal titles, all songs of the smaller one; else two, without a question |
| A version word ("Live", "Remixes") in only one of the titles | Two albums |
| Two equal plain titles with nothing else in common | A question |
| Two streamed albums with the same title and the very same picture, by different artists (a soundtrack) | One album, unless the picture is on albums of more than three names, or they have different songs at one place |

An album shows one edition by default. Hidden editions come last; then one with files goes first, then one with lossless
files, the most songs that can be played, the most tracks, and the oldest entry. A curator can
[pin another](MANUAL-EDITS.md).

## 5. Artists: one entity, many names

An artist is found by name key: letter case, punctuation and a leading "the" don't matter, accents do. Every name that a
source or a file uses is kept as an alias.

| Situation | Decision |
|---|---|
| The names differ only in accents or word breaks, and they share a MusicBrainz id, a song of one length, or an album | One |
| The names differ only in accents, with nothing shared | A question |
| The same words in another order ("Kato, Hana") or joined otherwise ("&", "y"), and they share one of these | One; two when they share nothing |
| MusicBrainz lists the other's name for one of them, in the same script, and they share a song or an album | One |
| Two different MusicBrainz ids | Two |
| A person wrote a disambiguation for one of them | Two |
| One MusicBrainz id, and MusicBrainz lists both names for it (another script, a former name) | One |
| MusicBrainz knows one of them and lists the other's name as one of its names, in another script | One, when the name has two words or is long, and no other artist here has it |
| One page at YouTube Music for both | One when the names are in different scripts or alike, else a question |
| One MusicBrainz id otherwise, and the names aren't alike | A question |

**Credits.** Strong separators (`;`, ` / `, `feat.`) split a printed credit into artists. Weak ones (`&`, `+`, `,`, `and`, `con`, `、`)
don't, because "Earth, Wind & Fire" is one artist. When the library knows each of the names on its own, a credit rule is
made for that text. It is in the journal and can be undone. [Credit rules](MANUAL-EDITS.md#credit-rules) can be written
by hand too.

**Relations.** `artist_relation` holds `member_of`, `subgroup_of`, `renamed_to`, `founder_of`, `supporting_musician_of`,
`tribute_to`, `collaboration`, `is_person` and `spin_off`, taken from MusicBrainz between artists in the library.

**Families are computed, never stored.** Artists that share members are found when they are asked for. Statistics can
count a family together; the artists stay separate.

## 6. Copies of one song

| Field | Values |
|---|---|
| `kind` | `local` (a file), `remote` (a stream), `cached`, `cd` |
| `provenance` | `rip`, `rip_verified`, `transcode`, `download`, `purchase`, `stream_cache`, `stream`, `upload`, `capture`, `unknown` |
| `service` | Where it came from: `spotify`, `ytmusic`, `youtube`, `soundcloud`, `bandcamp`, `deezer`, `tidal`, `qobuz`, `itunes`, or nothing |
| `origin_by` | Who said so. What a download recorded beats the scanner's guess, and a person's word beats both |

By default a local file plays before a stream; among files a lossless one goes first, then the higher bit depth, sample
rate and bitrate. Rules and pins that change this are in [Which copy plays](COPY-RULES.md).

## 7. Merging and undoing

- A merge is one journal event with its evidence, its features and the full list of changed rows.
- A question goes to the review inbox. Accepting merges the pair; rejecting keeps it apart. Of several that are alike only
  as many are asked as could settle them all: three songs are two questions, and the third comes after a "no".
- A pair that was rejected, or whose merge was undone, is not merged or asked about again.
- The id that was merged away keeps working: reads answer 308 to the one that stayed.
- Plays, likes, ratings and playlist entries move with a merge and come back with its undo.

| Route | Does |
|---|---|
| `GET /api/reviews`, `GET /api/reviews/{id}` | Open questions |
| `POST /api/reviews/{id}`, `POST /api/reviews/batch` | Accept or reject |
| `POST /api/merges` | Merge two artists, albums, editions, recordings or genres by hand |
| `GET /api/history`, `GET /api/library/{kind}/{id}/history` | What was changed, and why |
| `POST /api/history/{id}/undo` | Take one change back |

`python3 docs/scripts/library-health.py DB` checks a database for states that these rules should never leave.

## How well remasters are recognised

Measured on 24 December 2026 with the catalogue file: 282 artists with remastered songs, 88,610 songs. Each remaster was
compared with the same artist's other songs of that name [G-072]. A program that shares no code with chorus read which
titles say the same but for the remaster.

| The two songs | Pairs | One | A question | Two |
|---|---|---|---|---|
| Same title but for the remaster, lengths within 2 s | 2,678 | 2,653 | 14 | 11 |
| Same title but for the remaster, 2 to 7 s apart | 1,558 | 31 | 1,139 | 388 |
| Same title but for the remaster, further apart | 1,864 | 8 | 0 | 1,856 |
| One names another version ("Live", "Remix", "Demo") | 3,040 | 18 | 3 | 3,019 |

- The 11 that stay two are written with other spaces or marks: "Bigfoot" and "Big Foot". The 14 questions have one song
  from a live album.
- A remaster of a radio edit, a remix or a new recording stays apart from the plain song. The first row leaves out the 90
  such pairs.
- In 2,493 more pairs the titles differ in other words, such as a guest or the film a song is from. chorus made 318 of
  them one. The 26 of these that were read through looked right.
- No wrong join by name and length was found. Of the 18 in the last row, 16 share an ISRC and the other two are the
  same recording. A few of the 16 are different mixes that their label gave one code.
- Of all pairs of one artist's songs with one ISRC, 0.3 % are more than 15 s apart: an edit and the full song, or two songs
  of one concert. There the code proves nothing, and the names and lengths decide. What was one before stays one.

## Limitations

- A song's page lists the remixes, edits and samples of it that are here, and what it was made from.
  A medley's page lists its songs, and theirs the medley: those chorus finds itself, and those MusicBrainz names by their works.
- Fingerprints are not compared.
- `service` is known for what chorus downloaded itself and for files under a folder named after one, such as `Spotify/`.
  Files another program put under `Downloads/` have none, as their tags seldom say it, and chorus doesn't guess. It can be
  set by hand, and a file moved under such a folder takes its service.
