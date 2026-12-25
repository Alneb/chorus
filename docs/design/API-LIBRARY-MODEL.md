# API: the library model

The routes that show the library as chorus models it: albums with all their editions, printed track lists, recordings
with their copies, and artist profiles. It is for client developers; the general conventions are in [API](API.md).

## The model

| Entity | What it is |
|---|---|
| Release group | An album, whatever its edition |
| Release | One edition of an album: a pressing, a remaster, a download |
| Medium | One disc or side of a release |
| Track | A place on a medium, with its title as printed |
| Recording | The song itself, wherever it appears |
| Copy | A way to play a recording: a file, or a song at a stream provider |

This follows MusicBrainz's data model. [Identity](IDENTITY.md) explains how files are sorted into it.

## Routes

All are `GET` and need the `library` scope, except the stream, which needs only its signed URL.

| Route | Answer |
|---|---|
| `/api/library/release-groups` | Albums, by title with `offset` or in id order with `after` |
| `/api/library/release-groups/{id}` | An album, its editions with the oldest first, and which one is the default and why |
| `/api/library/releases/{id}` | An edition (date, status, country, barcode, packaging, formats) with its media and tracks as printed |
| `/api/library/recordings/{id}` | A song: credit, ISRC, MusicBrainz id, version, roles, where it appears, and its other versions here |
| `/api/library/recordings/{id}/copies` | Its copies, best first |
| `/api/library/recordings/{id}/versions` | The versions the stream providers have: studio, concerts, uploads, covers. `silent` names providers that gave no answer |
| `/api/library/artists/{id}/profile` | An artist: kind, disambiguation, aliases, relations, albums |
| `/api/library/artists/{id}/info`, `/api/library/release-groups/{id}/info` | Text, links and portrait with their sources ([Artist information](ARTIST-INFO.md)) |
| `/stream/copies/{id}` | One copy's audio |

In Rust, `chorus_client_core::catalog` has a typed method per route.

## Credits

A credit is a list of parts `{artist, name, credited_as, join}`: the linked artist and their main name, the name as
printed, and the text that joins it to the next part. A client can show "Metric feat. Brie Larson", link each name, and
still show the printed spelling where it differs from the artist's main name.

## The default edition

Lists show one edition of each album. Unless a curator pinned one, chorus picks it by these rules, in order:

1. an edition that is not hidden;
2. one with files here;
3. one with a lossless file here;
4. the one with the most present copies;
5. the one with the most tracks;
6. the one that was added first.

`default` in an album's answer is `{edition, reason, rule_pick}`. `reason` names the step that decided:

| `reason` | Meaning |
|---|---|
| `pinned` | A curator chose it |
| `only_edition` | There is no other |
| `visible`, `owned`, `owned_lossless`, `most_present_copies`, `most_tracks`, `first_added` | The rule that separated it from the next best |
| `stale` | The stored default is not what the rules pick now; `rule_pick` says what they would. The next scan settles it |

Each edition carries its `rank`, the facts the rules looked at, so a client can show the evidence. The rules are
`chorus_domain::catalog::explain_default`; a store test compares them with the SQL that settles the default after a scan.

## Hidden and owned

- **Hidden** is a song a curator hid, an album all of whose songs are hidden, or an artist all of whose albums are. A
  hidden album, edition, song or artist answers `404`, and a hidden track is left out
  of its medium. A user who turned on `show_hidden` ([Settings](SETTINGS.md)) sees them, marked `hidden`.
- **Owned** says that a file of it is here. Lists name what is owned; pages also answer for songs that only stream.

## Copies

The list of copies is what a format selector shows. Its fields:

| Fields | Content |
|---|---|
| `kind`, `status`, `provider`, `service`, `provenance` | A local file or a stream, whether it is there, and where it came from |
| `media`, `codec`, `codec_known`, `explicit`, `lossless`, `bitrate_kbps`, `sample_rate`, `bit_depth`, `channels`, `duration_ms` | The audio |
| `path` | The file's path relative to its library directory |
| `segment_start_ms`, `segment_end_ms` | The part of a longer file this copy is, or `null`. `codec` is that of the file; the part is sent as FLAC |
| `found_on_track`, `found_on_edition` | The track and edition whose tags named the file |
| `pinned`, `pinned_on` | Whether the caller pinned it, and for which edition |
| `plays_by_default` | Whether `/stream/{track}` plays this copy |
| `stream_url` | Its signed URL, `null` without the `stream` scope or when it cannot be streamed |

Without a pin or a rule, a local file goes before a stream. Then lossless goes before lossy, and bit depth, sample rate
and bit rate decide the rest. A person's pins and rules override this order ([Which copy plays](COPY-RULES.md)).

`/stream/copies/{id}` takes the same `format`, `max_kbps`, `offset` and `Range` as `/stream/{track}`. Its signature is for
that copy only. A copy whose file is missing answers `404`.

## Relations, roles and manual edits

- An artist's `relations` (member of, collaborator and so on) and a song's `versions` come from MusicBrainz, and only
  between things that are in the library.
- A song's `roles` say who wrote it, as its files' tags name them.
- Edits made by hand are applied to every read. [Manual edits](MANUAL-EDITS.md) lists what can be edited.

## Code

| Part | Where |
|---|---|
| Rules and enums | `crates/chorus-domain/src/catalog.rs` |
| Reads | `crates/chorus-store/src/catalog.rs` |
| Bodies | `crates/chorus-wire/src/catalog.rs` |
| Routes | `crates/chorus-api/src/catalog.rs`, streams in `library.rs` |

## Limitations

- Copies that are a part of a stream, or on a disc, cannot be played: they answer `404` [G-007].
