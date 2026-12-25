# Copy rules: which copy plays

A song can be in the library more than once: a FLAC rip, an Opus file, a stream from a provider. This page
describes how chorus chooses the copy that plays, and the API with which a user changes that choice. It is for
people who build clients and for developers.

Every rule belongs to one user. Nobody else's playback changes.

## Which copies can play

Every playable copy of a recording can play on any track of that recording. A track's own copy comes first:

| The track has | It chooses among |
|---|---|
| a file of its own | its own copies, and the pinned one |
| a stream of its own, and no file of the song is on the server | its own copies, and the pinned one |
| neither | every playable copy of the recording |

**Why:** the same recording on an album and on a compilation is one song, so a file on one of them serves both.
An edition that has its own file still sounds like that edition.

A guest is only offered streams ([GUESTS](GUESTS.md)).

## How the copy is chosen

The first of these steps that gives a copy decides:

1. **A pin.** The user chose one copy of this recording. A pin for this edition comes before a pin for every
   edition. The pinned copy may belong to another edition, and it must be playable.
2. **A rule.** Levels are tried from the narrowest to the widest: `edition`, `album`, `artist`, `all`. At each
   level, a rule for the current network comes before a rule for `any` network. A rule that matches none of the
   copies is passed over.
3. **The default.** The copy with the highest quality rank plays.

Three details:

- When several copies match a rule, the one with the highest quality rank plays. Equal ranks are decided by the
  lowest id, so the answer is always the same.
- While a file can play, only a pin or a `stream` rule chooses a stream.
- An `artist` rule counts for any artist credited on the track, its recording or its edition.

A client that doesn't name its network gets only the `any` rules.

## What a rule can prefer

| `prefer` | Chooses | Needs |
|---|---|---|
| `lossless` | a lossless copy | |
| `smallest` | the copy with the lowest bitrate; an unknown bitrate counts as large | |
| `codec` | a copy in this codec | `codec` |
| `provenance` | a copy with this origin | `provenance` |
| `stream` | a provider's stream | |

- `network` is `any`, `wifi` or `mobile`.
- `codec` is one of `flac`, `alac`, `wav`, `aiff`, `wavpack`, `ape`, `tta`, `pcm`, `truehd`, `dts_hd_ma`, `dsd`,
  `wma_lossless`, `mp3`, `mp2`, `aac`, `opus`, `vorbis`, `mpc`, `wma`, `ac3`, `eac3`, `dts`, `other`.
- `provenance` is one of `rip`, `rip_verified`, `transcode`, `download`, `purchase`, `stream_cache`, `stream`,
  `upload`, `capture`, `unknown`.

There is no rule for a folder. **Why:** a copy's origin stays true when the library is reorganised, and its folder
doesn't.

## API

All routes need the `playlists` scope.

| Route | Does |
|---|---|
| `GET /api/copy-rules` | your rules |
| `PUT /api/copy-rules` | sets a rule; it replaces the rule with the same target and network |
| `DELETE /api/copy-rules/{id}` | removes a rule; 404 when it isn't yours |
| `GET /api/copy-pins` | your pins |
| `PUT /api/copy-pins/{recording}` | pins a copy: `{"copy": "<id>", "edition": "<id>"}`; without `edition`, on every edition |
| `DELETE /api/copy-pins/{recording}` | removes a pin; `?edition=` names the one for an edition |

A rule for an album on mobile data:

```json
{
  "target": { "level": "album", "album": "<id>" },
  "network": "mobile",
  "prefer": "codec",
  "codec": "opus"
}
```

The target names its object under the key of its level: `edition`, `album` or `artist`. The level `all` names none.
A pin on a copy of another recording answers 400.

`GET /api/library/recordings/{id}/copies` lists the copies of a song. `plays_by_default` marks the one that plays
without a pin or network, `pinned` the pinned one, and `pinned_on` says for which edition.

## Clients

- The native stream route takes `network=wifi` or `network=mobile`.
- Subsonic clients can't name a network, so the `any` rules apply to them.
- The web offers lossless, smallest and stream. The terminal client steps through none, lossless, smallest, Opus,
  FLAC, MP3 and CD rips.
- Changes reach the user's other devices through the sync log as `copy_rules` and `copy_pin` ([SYNC](SYNC.md)).

A rule chooses among the copies that exist. Converting a copy for a slow connection is a separate step, with the
stream parameters `format` and `max_kbps` and the user's stream quality ([SETTINGS](SETTINGS.md)).

## In the code

| Part | Where |
|---|---|
| The rules, and the pure function that resolves them | `chorus_domain::copy_rule` |
| The copies a track can play (`served_copies`, `plays_its_own`) | `crates/chorus-store/src/browse.rs` |
| Rules: one per user, target and network | table `copy_rule` |
| Pins: one per user, recording and edition | table `copy_preference`; an empty `release_id` means every edition |
