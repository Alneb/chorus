# Metadata

How chorus collects facts about music from files, databases and streaming services, decides which source wins for each
field, and lets a person see and correct the result. For developers and administrators; the settings are in §13.

## 1. Overview

- Every source states facts about artists, albums, editions and recordings. Each statement is kept as a **claim**
  with its source, so nothing is overwritten and every shown value can be traced.
- A **field policy** picks the shown value from the claims. A person's correction always wins.
- A **judge** decides whether two things are the same. It needs evidence and states its reason. Sure matches are linked
  and can be undone; doubtful ones become questions in the review inbox.
- chorus only reads the files for this. Writing tags is a separate, explicit action
  ([tags and files](TAGS-AND-RENAMER.md)).

How recordings, editions and albums are modelled and merged is in [Identity](IDENTITY.md).

## 2. The pipeline

```text
file tags, MusicBrainz, catalogue, listens, streams
        │  read and normalised (§6.1)
        ▼
  records and claims (§5)  ──►  judge (§6.2–§6.3)  ──►  linked, or a review question
        │
        ▼
  consensus per field (§5.4)  ──►  the columns that lists and clients read
```

Consensus runs in the same transaction that changes the claims, so lists read plain columns and never recompute
anything.

## 3. Where things live

| Part | Place |
|---|---|
| Normal forms, claims, consensus, matching rules | `crates/chorus-metadata` |
| Clients of outside services | `crates/chorus-metadata-sources` (one cargo feature each) |
| The LRCLIB client | `crates/chorus-providers`, module `lrclib` |
| Tables and transactions | `crates/chorus-store` |
| Matching passes, exploring, pictures, texts | `crates/chorus-services/src/metadata` |
| Flags and the choice of sources | `crates/chorus-server/src/metadata.rs` |

## 4. The crates and their ports

`chorus-metadata` is pure: no HTTP, no database, no files. Its modules are `normal`, `model`, `consensus`, `rules`,
`aliases`, `lookup`, `neighbours`, `hearing`, `picture`, `relations`, `weblink` and `words`.

`chorus-metadata-sources` holds the adapters `musicbrainz`, `catalogue`, `acoustid`, `coverart`, `discogs`, `fanart`,
`listenbrainz` and `wikidata`, over a shared paced HTTP client (`web`). Only `chorus-server` names an adapter; everything
else works through the ports. A test in `chorus-server` (`tests/it/layers.rs`) enforces this.

### Ports

| Port | Module | Answers |
|---|---|---|
| `MetadataSource` | `lookup` | records by id, candidates for a query, contents, genres, relations |
| `PictureSource` | `picture` | whether a record can have a picture, and its front picture |
| `AudioLookup` | `hearing` | which recordings a fingerprint sounds like |
| `PeoplesWords` | `words` | the words people tag an artist, an album or a song with |

A `MetadataSource` states its `Capabilities`: the record kinds it has, and whether it can be asked by ISRC, by barcode
and by text. Its main methods:

| Method | Purpose |
|---|---|
| `by_id` | One record by its reference |
| `decode` | Reads a stored payload again, without asking the service |
| `candidates` | Records that may answer a `Query`. Only the most exact question the query allows is asked |
| `contents`, `best_known`, `artists_at` | An album's tracks, an artist's known songs, who a web address belongs to |
| `genres`, `relations` | Genres with weights, and links between entities |

A `Record` carries its reference, its facts, its tracks, what else it states, related records and the payload as the
service sent it.

## 5. The model: observations, claims, sources, consensus

### 5.1 Observation

An observation is what one source says about one thing, before any decision: a file's tags, a MusicBrainz release, a
stream's row. It has a source, a reference to the record, typed facts and a time. An observation never decides identity by
itself.

### 5.2 Source: one enum

`chorus_domain::source::Source` names every source. Its kind sets the prior used when two sources of one policy compete;
only the order of the priors matters.

| Kind | Values | Prior |
|---|---|---:|
| Person | `user` | 1.0 |
| The file | `file_tag`, `file_path`, `sidecar`, `audio`, `cd` | 0.9 |
| Curated databases | `musicbrainz`, `discogs`, `wikidata` | 0.85 |
| Commercial catalogues | `catalogue`, `spotify`, `deezer`, `itunes`, `bandcamp` | 0.6 |
| Audio identification | `acoustid`, `songrec` | 0.5 |
| Lyrics and art | `lrclib`, `musixmatch`, `genius`, `netease`, `qq`, `coverart_archive`, `fanart` | 0.5 |
| Listening services | `listenbrainz`, `lastfm`, `scrobble` | 0.3 |
| Unnamed | `provider` (older rows) | 0.25 |
| Streams | `ytmusic`, `youtube`, `soundcloud`, `bandcamp_stream`, `mixcloud`, `soulseck`, `chorus_peer` | 0.2 |
| chorus itself | `inferred`, `auto` | 0.1 |

The enum names more sources than have an adapter. The services chorus asks are listed in [Services](SERVICES.md).

### 5.3 Claim

A claim is one value of one field, stated by one source about one entity. It points at the file or the record that says
so, and has a confidence and a time.

- Fields are typed per entity (`ArtistField`, `RecordingField` and so on), so every field must have a policy.
- Fields with several values, such as ISRCs or genres, hold one claim per value.
- When a source changes its mind, the old claim is marked `superseded_at` and kept.
- Claims are an index. They can be rebuilt from the stored tags and the stored records.
- A person's edits are kept apart, in `user_override`, and applied last.

### 5.4 Consensus: who wins, per field

| Policy | Rule | Fields |
|---|---|---|
| `Printed` | The file only. Other sources are shown, never applied | Title and credit of tracks, recordings and editions; an album's title; track and disc numbers |
| `Canonical` | Person, curated, commercial, file, chorus | An artist's name, sort name, kind, disambiguation, MusicBrainz id and biography; an album's description |
| `FileFirst` | Person, file, curated, commercial, stream, chorus | Dates, country, status, barcode, label, catalogue number, medium format, album type, recording version and length, MusicBrainz ids |
| `Union` | Every value, each with its sources | ISRCs, external ids, aliases, genres, links, secondary album types |
| `Measured` | What was measured from the file | Duration |
| `Evidence` | Never shown; used by the rules | A stream's length |

**Why** titles are `Printed`: the file says what the edition in the library is called, and a database entry may describe
another edition.

When two sources disagree on a `Canonical` or `FileFirst` field after normalisation, the sources view marks the field and
shows both values. What a stream says marks nothing: it only fills what nobody else says.

## 6. The rules: one judge, many purposes

### 6.1 Normal forms (the one normaliser)

| Form | Rule | Used for |
|---|---|---|
| `NameKey` (artist, text) | Unicode compatibility form and full case folding. `&` reads as "and", apostrophes vanish, other punctuation separates words, dotted initials join (`R.E.M.` = `rem`). An artist's leading or trailing "the" is dropped. Accents stay | Finding an artist, album or title by name |
| `fold` | The text key without accents | Similarity and search |
| `sort_key` | A name as lists order it | Sorting |
| `Title` | A core, its decorations and a `RecordingVersion` | Comparing titles |
| `split_credit` | Strong separators (`;`, ` / `, `feat.`) split. Weak ones (`&`, `,`, `and`) do not | Comparing artists |
| `PartialDate` | A year, a year and month, or a full date | Release dates |
| `Length` | Milliseconds, with the precision the source has | Comparing lengths |

An artist whose name has no letter or number (`!!!`) is keyed by what is written.

`crates/chorus-metadata/tests/fixtures/normal-forms.jsonl` holds the expected form of a few hundred names. The Python
scripts have their own port of these forms, and `docs/scripts/normal.py` checks it against that file. A change to
`NameKey` also makes existing [catalogue files](CATALOGUE.md) stale.

### 6.2 Features: computed once per pair

`Features` describes a pair before anything is decided. Every field is optional, because a source may not state it.

| Group | Fields |
|---|---|
| Names | `title_core_equal`, `version` (equal, compatible, conflicting), `artists` (same, alias, band members, subset, none), `remaster_word` |
| Lengths | `length_delta_ms`, `length_fit` |
| Album | `album_core_equal`, `track_position_equal`, `tracks_compared`, `tracks_agreeing` |
| Ids | `shared_mbid`, `shared_isrc`, `isrcs_differ` |

The features are stored with each decision.

### 6.3 Purposes and their policies

The same pair may be good enough for one purpose and not for another. Each purpose has a policy and a length profile:

| Purpose | Question | Length profile |
|---|---|---|
| `merge_owned`, `group_editions` | Are these two the same in the library? ([Identity](IDENTITY.md)) | Merge |
| `link_source` | Is this outside record our entity? | Own |
| `pick_own` | Is this download the song that was asked for? | Own |
| `identify_audio` | Is this what the audio is? | Own |
| `pick_stream` | Is this stream good enough to play? | Stream |
| `link_listen`, `match_playlist_entry` | Which song is meant by this play or entry? | Listen |

| Length profile | Agrees within | Beyond that |
|---|---|---|
| Merge | 2 s | A question up to 5 s |
| Own | 3 s or 1 %, whichever is more | Conflict |
| Stream | 6 s or 2.5 %, whichever is more | Conflict |
| Listen | 3 s | A veto from 30 s |

A length that a source gives in whole seconds gets half a second of slack.

A `Judgement` can't be built without its evidence and its `Why`. The version of the rule set (`RULE_SET`) is stored with
it, so decisions of different rules can be told apart.

### 6.4 Matching with outside sources

**Editions.** chorus asks MusicBrainz the most exact question it can: the id in the tags, then the barcode, then the
tracks' ISRCs, then title and artist. At most five full records are read per edition, and at most two of them only because
they hold our tracks under another title: a famous song is on dozens of collections.

A streamed album is asked about by name and, in the same request, by the barcode that the [catalogue file](CATALOGUE.md)
gives for a song of it on an album of the very same name. That finds an album MusicBrainz names in another script, and
tells which edition the stream is of.

| Outcome | When | Effect |
|---|---|---|
| Sure | An id in the tags says so; ISRCs agree on at least half of the tracks; the barcode and every track agree; or title and artists agree with every track, with half of the tracks, or with one shared id. Where MusicBrainz has no lengths, every title at its place counts as agreeing; and one title with six tracks or more that are all as long as those at their places (within a second) is the same album, whatever the tracks and the artist are called there | Linked, as one event you can undo |
| Doubtful | Less than that, but the titles agree, or all our tracks do and they are three or more | One question in the review inbox |
| Nothing | No candidate fits | Asked again later, with a longer wait each time |

The sure records name the album and its recordings. The edition is linked only when the id, the barcode or the exact date
tells the editions apart; then it alone names the recordings. While it isn't known, a song that two editions give
different recordings stays without one.

Two titles are compared, and looked for, without their decorations, without the format a shop prints ("- Single", "EP")
and without the words that tell a soundtrack: "X (Original Soundtrack)" is "X: Original Motion Picture Soundtrack".
"Vol. 2" and "Volume II" are one, as "Pt. 1" and "Part One" are.
"(Album Version)", "(Original Mix)" and the like, in several languages, say only that this is the plain take.

Artists are looked for by name and by their MusicBrainz ids where they are known. When an album agrees with ours but is
by somebody of another name, that artist's own record is read: if it lists our name, the two are one artist written in
two ways, and nobody is asked. When nothing is found by our artist's name, MusicBrainz is asked once who else is
called so, and the album or the song is looked for by their ids.

**Songs on their own** are looked for by ISRC, then by artist and title, then by an ISRC that a match told (§8.2). Most
streams tell no ISRC, so the local catalogue's is asked with when it knows the song. One is linked only when a single
record fits, or a single one of those that fit is on our album or has an id that a match told of the song. No question is
asked of a person otherwise.

- A title in two scripts ("雨 - Ame"), as YouTube Music writes many, is looked for by either name: MusicBrainz has only one
  of them. A song on an album fits by one of its names too, when the lengths agree.
- MusicBrainz has a famous song hundreds of times and answers with a hundred at most, so it is asked only for those about
  as long as ours.
- What an upload adds to a title, such as "(Official Video)", isn't searched for.
- Without a length a song is never linked by its name. Once its length is learned (Bandcamp's come from the song's page),
  the song and its album are looked for again at once.

**A search by a person** uses the same sources through `POST /api/metadata/lookup` (§11). Candidates for an edition are
judged by the rules above; those of a typed query are listed as the source ranks them. A search links nothing.

A match that a person refused is remembered as `blocked` and is not made again.

## 7. What flows in

| Inflow | Becomes |
|---|---|
| A library scan | The file's tags, then claims of source `file_tag` |
| MusicBrainz, the catalogue | Records, links and claims |
| Last.fm, Bandcamp's pages | [Genres](GENRES.md) |
| Wikidata, ListenBrainz | Texts, links, genres, neighbouring artists ([artist information](ARTIST-INFO.md), [genres](GENRES.md)) |
| Lyrics and pictures | Their own tables ([lyrics](LYRICS.md), [cover art](COVER-ART.md)) |
| Plays and imports | Listens, linked to recordings ([merging listens](LISTEN-MERGE.md)) |
| Streams and downloads | Copies of recordings ([discovery](DISCOVERY.md)) |
| A person's edit | An override ([manual edits](MANUAL-EDITS.md)) |

## 8. Metadata and discovery

Discovery finds streams for a song, and metadata says which song is wanted.

### 8.1 What metadata gives discovery

- The expected artist, title, version, length and ids of the song.
- The names an artist is known by. A band is also accepted when a service credits its members, but only when their
  membership is known.
- The names of upload channels never become an artist's aliases.
- The names the catalogue file has for the song's ISRC. A listen's ISRC is the scrobbler's, else MusicBrainz's. For a
  listen, and for a stream that replaces a refused one, these names only help to judge the rows that came: no service is
  asked again because of them.

### 8.2 What discovery gives back

What a stream says is evidence for choosing a stream. It never creates or merges an artist, an album or a recording by
itself. What a sure match tells is kept or read where it stands:

| Told by | What | Kept as |
|---|---|---|
| The stream's service (SoundCloud) | the song's ISRC | a claim about the song, seen in the sources view |
| The stream's service | the song's title, when the song has no name like it here: often the one in another language | a claim about the song, seen in the sources view. It renames nothing, and no search finds the song by it |
| The stream's service | the year of the album | a claim about the edition the song is on. It dates the edition only while nobody else does |
| A playlist entry or a listen matched to the song | its ISRC and MusicBrainz id | read from the entry or the listen |

**Claims of a stream's row** (`chorus_store::stream_says`). The title is only kept from rows the label wrote, never from an
upload's text. The year is only kept when the service names the album that the song is on here, and not beside a date that
no claim accounts for. What a later row leaves out stays as it was told before.

**The ids** (`chorus_store::learnt_ids`) are used in two places, both only for songs whose files name no ISRC:

- They choose between MusicBrainz records that all fit a song by its artist, title and length.
- MusicBrainz and the catalogue file are asked by at most two told ISRCs, last of all and only when nothing else found the
  song. MusicBrainz is asked about several songs in one request. The ISRC proves nothing: the record must fit by title,
  artist and length as one found by name must, so a wrong ISRC finds nothing. An unknown length doesn't fit.
- A song asked about in vain waits one to eight weeks for its next question. An id told since makes it due at once, at
  most once a day.

**Weak links** (`metadata/which.rs`, `Weak`). A song that no album's list named is also linked when

- several MusicBrainz records fit and all name the same artists: MusicBrainz lists many songs more than once. The one on
  the most albums is taken, then the nearest in length, and trusted at most 0.85.
- none fits to 2 s, but one within 5 s is by exactly the song's artists, known by their MusicBrainz ids. A stream often
  has a few seconds more than the album. The same for a record whose length nobody wrote there. It is trusted at most 0.8, and never for a song whose ISRC is known.

Such a link says who the artists are. Like the links below it merges no songs and gives the song no MusicBrainz id.

A link that rests on such an id is trusted at most 0.9:

- It never merges songs. The rules for that don't read these ids, nor links made by text, as this one is. The link
  gives the song no MusicBrainz id, by which a scan would put a file to it, and says nothing about its artists. The ISRCs
  of a catalogue record found this way are no surer than the one that found it.
- A listen counts only when its match is at least 0.9 sure.
- When a stream is split off, its claim goes with it. An entry or a listen that is matched to another song counts there.
- A link that was chosen or found by such an id is taken back, in the journal, at the next pass after no match tells the id of the
  song any more. The pair isn't refused, and the song is asked about again like any that wasn't found.

`StreamObservation` in `chorus_domain::stream_evidence` is the type for it: the row's titles, its uploader and its
length, and why it was picked.

## 9. Sources

Every source is optional. [Services](SERVICES.md) says what each one is sent, its pace and its terms.

### 9.1 MusicBrainz

The main source for ids, editions, credits, relations and genres. On by default, at one request a second. A contact
address can be set, which MusicBrainz uses to reach whoever runs the server. For a mirror of your own, set its address and
a shorter interval.

One request a second is little for a library of streamed songs, so chorus asks for less and in order:

- **Ten questions in one request.** Most streamed songs aren't in MusicBrainz, and one answer says so of ten of them. If the
  answer is longer than one page (100 hits), the ten are halved. Questions by id or
  barcode still go one release at a time.
- **Only albums with our title are read whole.** No other can be ours.
- **Who took part, with the relations.** What a song samples, covers or is a remix of, who played, produced, mixed and
  recorded it, and who wrote its works come in one request a song, asked again after 180 days. The credits are kept beside
  the file's (`credit_role`, source `musicbrainz`) and never written into a file. A person has one line for each role: the
  file's word goes first, and MusicBrainz adds the instrument.
- **Whom a credit means** is told by the MusicBrainz id, then by the name on that very song. When another artist here has the
  name, the credit is left out: none is better than a wrong one.
- **People first.** What somebody waits for goes before the background's requests.
- **Failures are tried again:** three times in the background, once while somebody waits. **Why:** MusicBrainz often answers
  with an error of its own (500, 504), and each one used to end the pass.

### 9.2 The catalogue file

A local file with Spotify's catalogue, read without asking anybody. It gives ISRCs, barcodes, popularity, genres and
picture ids. See [Catalogue](CATALOGUE.md).

### 9.3 AcoustID

Names a song by its sound: when a person asks, and for [files without tags](TAGS-AND-RENAMER.md#files-without-tags) that
nobody knows by name. See [Fingerprints](FINGERPRINTS.md).

### 9.4 Discogs

Asked when a person looks: from the sources view, and from its own pages. In the background it is asked only whether an
album has the song of a [file without tags](TAGS-AND-RENAMER.md#files-without-tags). Its answers are shown live and never
stored; only the id of the page is kept.

An artist or album page leads to its Discogs page: an album with its editions, an edition with its labels, pressing,
matrix numbers and credits, an artist with their records, a label with its own. Every name leads on to the next page.
The page is known by the link MusicBrainz or a person gives; without one, its name is searched for there. The server
holds the last 40 answers in memory for an hour, so going back asks nothing. Pictures of the pressings aren't shown.

Who took part in the albums comes from another place: the **public file** of all releases that Discogs puts out each month
(<https://data.discogs.com>), whose contents may be kept. With the setting `people_lookup` (off by default) the server
reads the newest one, once: some 11 GB, unpacked and looked through as they arrive, and not stored. A broken connection is
taken up where it ended.

- **Which edition:** an album is found by the number under its bars, or by its artist and title. An edition counts when it
  has four of five of the album's songs. One edition speaks for an album, the one that says the most: several would name the
  engineers of each reissue as if they had made one record together.
- **What is kept:** who played, wrote, produced, recorded, mixed and mastered; not who made the sleeve. What is said of some
  songs only is kept with those songs.
- **Where:** apart from the library's artists, in tables of their own. Most of these people are nobody else here, and would
  fill the search and every device's copy. A name leads to an artist only when the album already names that artist.

### 9.5 Lyrics and art

LRCLIB, the Cover Art Archive, fanart.tv and Wikidata each answer for their own field only. See [Lyrics](LYRICS.md),
[Cover art](COVER-ART.md) and [Artist information](ARTIST-INFO.md).

### 9.6 ListenBrainz

Neighbouring artists, the list of new releases, and genres.

## 10. Tables

| Table | Holds |
|---|---|
| `source_record` | A record as the service sent it, compressed with deflate; one per source, kind and external id |
| `claim` | One statement (§5.3), pointing at a file or a record |
| `source_link` | Which outside record an entity is: `linked` or `blocked`, the method (`tag_id`, `isrc`, `barcode`, `alignment`, `text`, `record`, `user`), the features and the event |
| `lookup_cache` | Questions already asked: the outcome and when to ask again. Failures are never stored as answers |
| `mb_lookup`, `lyrics_lookup` | The same, for listens and for lyrics |
| `artist_edge` | Neighbouring artists and shared membership |
| `user_override` | What a person set, field by field |

What the sources said takes about half a gigabyte at 100,000 songs when everything is identified and every source is on,
about 5.5 KB a song. `docs/scripts/claim-weight.py` fills the tables with a small made-up library, answers of the services'
shape included, and scales it up; with a database as its argument it measures that one.

| Step | Adds at 100,000 songs | Mostly |
|---|---|---|
| The files' tags, fully tagged | 157 MiB | 1.8 million claims, a third of it their indexes |
| Every album at MusicBrainz | 176 MiB | 65 MiB of records, 77 MiB of claims |
| Every song in the catalogue | 108 MiB | a record, a link and a kept answer for each song |
| Every artist at MusicBrainz, Wikidata and ListenBrainz | 92 MiB | the texts, and 100 neighbours each |

This is an estimate, not a measurement of a real library: a scan in many parts leaves pages less full, and values a source
took back stay beside the new ones. The number of songs decides, so nothing is dropped or thinned out for its size.

## 11. API and clients: exploring and correcting

`{kind}` is `artist`, `release_group`, `release` or `recording`. An id that was merged away answers 308 to its successor.

| Route | Scope | Does |
|---|---|---|
| `GET /api/metadata/{kind}/{id}/sources` | `library` | Every field with its claims, the winner and any disagreement; every link |
| `POST /api/metadata/{kind}/{id}/links` | `curate` | Links a record by hand |
| `DELETE /api/metadata/{kind}/{id}/links/{source}` | `curate` | Says that a link is wrong; it is not made again |
| `POST /api/metadata/{kind}/{id}/fields/{field}/use` | `curate` | Uses one source's value: `{"source", "value"}` |
| `GET /api/metadata/sources` | `library` | Which sources are on, and what they can answer |
| `GET /api/metadata/records/{source}/{kind}/{external_id}` | `library` | One outside record. 409 when the source is off, 502 when it can't answer |
| `GET /api/discogs/{kind}/{id}` | `library` | A page of Discogs: `master`, `release`, `artist` or `label`. 409 without a token |
| `GET /api/discogs/{kind}/{id}/list` | `library` | An album's editions, an artist's or a label's records, page by page |
| `GET /api/discogs/search` | `library` | What `q` finds at Discogs |
| `POST /api/metadata/lookup` | `library` | Candidates for an edition, a recording or a typed query |

A lookup takes exactly one of `release`, `recording` (with `"source": "acoustid"`) and `query`:

```json
{ "source": "musicbrainz", "query": { "kind": "release", "title": "Red", "artist": "King Crimson" }, "limit": 10 }
```

`limit` is 10 by default and 25 at most.

The web app has a sources view on artists, albums and songs, and compares an edition with a candidate side by side. The
terminal app opens the same with `M`: `m` asks, `Enter` links or uses a value, `x` refuses a link.

## 12. Where the rule files live

The rule files stay in `chorus-domain` (`key.rs`, `title.rs`, `split.rs`, `release.rs`, `matching.rs`, `listen.rs`,
`identity.rs`, `stream_match/`) and `chorus-metadata` re-exports them. New code imports them from `chorus-metadata`.

## 13. Commands and settings

| Command | Does |
|---|---|
| `chorusd metadata match [--limit N]` | One pass of matching editions with MusicBrainz |
| `chorusd metadata link-catalogue` | Links recordings with the catalogue file |
| `chorusd metadata gather [--art-cache DIR]` | One pass for texts and pictures |
| `chorusd metadata stats` | How much is matched, per source |

| Option | Default | Meaning |
|---|---|---|
| `--musicbrainz` | on | Ask MusicBrainz |
| `--musicbrainz-url` | musicbrainz.org | The server to ask |
| `--musicbrainz-contact` | the project's address | Contact in the User-Agent |
| `--musicbrainz-interval-ms` | 1000 | Between requests; at least 1000 for musicbrainz.org |
| `--musicbrainz-sweep-secs` | 600 | Between passes |
| `--catalogue` | none | The [catalogue file](CATALOGUE.md). One that can't be opened is logged and left off |
| `--wikidata` | on | Texts and portraits |
| `--similar-artists` | on | ListenBrainz: neighbouring artists, new releases, genres, an artist's best-known songs |
| `--cover-art-archive` | on | Covers for albums without one |
| `--info-languages` | `en` | Languages for texts, in order |
| `--fanart-key-file`, `--discogs-token-file`, `--acoustid-key-file`, `--acoustid-user-key-file` | none | Files holding a key. One that can't be read stops the start |
| `--identify-untagged` | off | AcoustID and Discogs are asked about [files without tags](TAGS-AND-RENAMER.md#files-without-tags) in the background |

Every option can also be set by environment or in the settings file; see [Deployment](../DEPLOY.md).

## 14. Background passes

| Pass | Again after |
|---|---|
| Matching editions | A longer wait after each miss |
| Who an artist is, by their page | A longer wait after each miss; 100 per pass |
| Reading linked records again | 90 days, ten per pass |
| Texts and pictures | 30 days for a record that is asked for; a week, then longer, for "nothing found" |
| Files without tags | A week for one nobody knows, then longer; 25 per pass |
| Relations | 180 days |
| Genres | 180 days; from Last.fm 30 days |

All passes stop with the server and continue where they were.

## 15. Failure handling

| Situation | Behaviour |
|---|---|
| A service says "wait" | Left alone for the time it names |
| A service is down | The pass ends for that source; the others go on. Nothing is stored |
| A service has nothing | Remembered in `lookup_cache`, asked again later; albums and songs also once when a new version asks better, and when an artist of theirs gets their id there |
| A record is gone | What it said stays |
| A link is undone | The claims and pictures it brought go, and with them the links it led to |

## 16. Auditing

`docs/scripts/metadata-report.py` reads a database and reports the coverage per source, the disagreements per field and how
many matches were automatic, asked or missing. With `--labels FILE` (a CSV of pairs judged by hand) it also counts wrong
links.

## 17. What clients keep offline

A client's local copy holds the resulting values, not the claims. The sources view, texts about artists and lookups need
the server. See [Local copy and offline](MIRROR.md).

## Romanised names

A name in another script can be shown in Latin letters beside the original.

- An artist's own romanised alias is used where a source gives one. Otherwise chorus generates a reading.
- A generated reading is never used to decide identity. Search also finds names by it.
- Lists place a name in another script by its Latin form: of an artist the sort name if that is Latin, else the
  romanised alias, else the reading; of titles and printed credits the reading. "Волна" stands under V. The server keeps
  the form in `sorts_as` beside the name, so that a list still comes from an index; it is read when a change is committed,
  and again when the title, the sort name or the romanised alias changes. The clients' own lists follow the same rule
  (`sorting` in `chorus-client-core`).
- `POST /api/romanise` answers readings for up to 1,000 texts, 100,000 bytes together. The lines of a song belong in one
  request: together they tell which language it is in.
- A song's own romanised lyrics go before a generated reading ([LYRICS](LYRICS.md) §6).

How each script is read:

| Script | How | What to expect |
|---|---|---|
| Japanese | By its grammar on the server (`chorus-readings`) | "Kesarete yomichi o hau koe-tachi ni kotaete". Right for most lines; a character with several readings can get the wrong one |
| Chinese | Pinyin without tones, a space between syllables (`chinese.rs`) | Good. Characters with several readings by a short list. Cantonese is read as Mandarin |
| Korean | Revised Romanisation, with the sounds that change inside a word | Good |
| Greek | ELOT 743 | Good |
| Cyrillic | Letter by letter; Ukrainian has its own rules, seen by its letters | Good |
| Scripts of India | By letter, with the vowel each consonant has, and without those nobody says | Good for Hindi, fair for the others |
| Thai | By letter, with vowels in the order they are said | Fair: no spaces between words, vowels that aren't written are missing |
| Arabic, Persian, Hebrew | By letter | Poor: most vowels aren't written |
| Others | By letter, from the tables of any_ascii | Fair |

- **Japanese.** The text is cut into words with the IPA dictionary, as MeCab does it: of all ways to cut it, the likeliest.
  Verbs and their endings are written as one word, particles apart, as "wa", "e" and "o". It is Hepburn, with long
  vowels as they are written ("ou", "uu") and "n'" before a vowel. A name written in hiragana alone stays one word:
  "Itoukanako".
- The dictionary is in the program, 4 MB, so no build and no server downloads anything. In memory it takes about 15 MB
  from its first use. `docs/scripts/japanese-dictionary.py` makes it, and holds the corrections for songs, such as 灯 as
  "hi". **Why this one:** on 78 lines its readings were wrong in 10 as it is, those of UniDic in 11 and of Sudachi in 13;
  both of these take over 100 MB on disk. The cutting is a small piece of code here (`analysis.rs`) and
  no library, because the usual one for Rust, lindera, downloads its dictionary while it builds.
- **The apps** don't carry it. They ask the server, and sort their own lists with a simpler reader (`kakasi`), so the
  place of a Japanese name can differ a little between an app's own list and the server's.
- **Japanese or Chinese.** A text with kana is Japanese. One of Han characters alone is Chinese when it has characters or
  words that Japanese doesn't, or when the texts asked about with it are Chinese. Else it is Japanese, so the name of a
  Chinese artist in traditional characters is often read as Japanese, unless a source gives a romanised one.

## Limitations

- A mark for explicit songs comes from the stream's service, or from a file's own `ITUNESADVISORY` (`rtng` in MP4). A song
  that streamed before chorus kept the mark gets it when its service lists it again.
- Metadata gives discovery no expected list of a song's versions. A row's version is read from its own title and
  compared with the version that is wanted, which needs no list. MusicBrainz's list would take at least one more request
  for each song, and says too seldom which of its recordings is which version.
- The rule files are not yet moved into `chorus-metadata`, and `mb_lookup` and `lyrics_lookup` are not yet part of
  `lookup_cache` [G-306].
- The answers of several sources are combined only for [files without tags](TAGS-AND-RENAMER.md#files-without-tags)
  [G-134], and the scorer is not learned from decisions [G-229].
- An album list of one genre places names in other scripts after the Latin ones, not by their readings.
