# Copy rules: which copy plays, per user (session 008)

A song can have several **copies** (a FLAC rip, an Opus download, later a streamed or cached one).
When a user presses play, chorus picks one. This document is how the user steers that pick.

## The owner's answers (session 008)
- An album-level choice is a **rule**, not a file (a copy is one file of one track). A rule picks
  by **format** (a codec, "lossless", "smallest"), by **source** (a provenance such as "rip" or
  "download", or a library top folder such as `Originals/`), or says **"stream, don't use mine"**
  (prefer a streamed or cached copy; meaningful once discovery lands, M8).
- Rules exist at four **levels**: one edition, the whole album (every edition), an artist, and
  everything (the user's general preference). The narrower level wins.
- Rules can differ **per network**: Wi-Fi, mobile data, or always. The phone says which network it
  is on when it asks for a stream; a client that doesn't say gets the "always" rules.
- A **song pin** (`copy_preference`, built: `/api/copy-pins`) names one exact copy and beats every rule.
  It holds on every edition, or on **one edition** (built in session 009), where it beats the
  every-edition pin: the album plays its FLAC while the compilation keeps its own remaster.

## Resolution, for a track, a user and a network
1. The user's song pin for the track's recording on the track's edition, else on every edition, if
   that copy can play (it may be a copy found on another edition of the same recording).
2. Rules from narrow to wide: edition → album → artist (any artist credited on the recording) →
   everything. At each level a rule for this network beats an "always" rule.
3. The first rule that matches at least one playable copy of the track decides, among the copies
   it matches, by the default order (`copy.pick_rank`: lossless, then bit depth, sample rate,
   bitrate). A rule that matches nothing falls through to the next level.
4. Nothing decided: the default pick (`pick_rank`).

The same resolution serves `/stream/{track}`, Subsonic `stream`, play recording (the copy heard)
and the copy list's `plays_by_default`. Transcoding stays a separate wish of the client
(`format`, `max_kbps`): a rule picks the *copy*; the client may still ask for a transcode of it.

## Schema (replaces `copy_preference.release_id`, which could not express this)
- `copy_preference` keeps song pins only: `(user_id, recording_id, copy_id)`, one per recording.
- `copy_rule(id, user_id, level, artist_id | release_group_id | release_id (by level; none for
  'all'), network ∈ {any, wifi, mobile}, prefer ∈ {codec, lossless, smallest, provenance, root,
  stream}, codec (for codec), provenance (for provenance), root_id (for root), created_at)`, one rule
  per (user, level, target, network). CHECKs tie each `prefer` to its one argument.

## Prior art
- **Plexamp, Symfonium, Finamp:** quality per network (Wi-Fi vs cellular), as transcoding
  settings on the client. We take the per-network split; we add the copy choice, since chorus
  holds several copies of one song, which those servers don't model.
- **Navidrome:** transcoding per player; no per-album choice. **beets:** one file per track.
- **Roon:** picks among duplicate files by quality, with a per-album "primary version". Closest
  to our edition/album rules; we generalise it to formats and sources at every level.

## Sync
A rule change is a private `copy_rules` change for the user; clients refetch the copy lists they
hold (their `plays_by_default` may change). `plays_by_default` is computed for the "always"
network; a client on mobile resolves the same rules itself from `GET /api/copy-rules`.

## As built (session 008)
- **Domain:** `chorus_domain::copy_rule`: `Network`, `RuleLevel`, `RuleTarget`, `Prefer`, `Candidate`, `Rule` and the pure `resolve` (unit-tested: pins, levels, fall-through, networks).
- **Store:** `copy_rule` table (uuid, one rule per user, target and network; CHECKs tie the level to its target column and `prefer` to its argument); `copy_preference` holds song pins only (its `release_id` dropped). `browse::served_copy(conn, track, user, network)` gathers the pin, the track's playable copies and the reaching rules, then calls `resolve`. Merges repoint `copy_rule`'s release, group and artist.
- **API:** `GET /api/copy-rules`, `PUT /api/copy-rules` (`CopyRuleIn`: `target` tagged by `level`, `network`, `prefer` flattened: `codec`, `lossless`, `smallest`, `provenance`, `folder`, `stream`), `DELETE /api/copy-rules/{id}`. Scope `playlists`. The native stream takes `network=wifi|mobile`; Subsonic streams and plays use `any`.
- **Sync and mirror:** change `copy_rules` (no subject row); the client mirrors the rules as one document and refetches every copy list it holds.
- **Limits, for now:** copy lists' `plays_by_default` is computed for `any`; the copy heard in a play is computed for `any` (a play report doesn't carry the network yet). `folder` names a `library_root.path`; the library-folders refactor will revisit it.

## Per-edition pins (session 009)
The owner wanted pins per edition (session 008: "will be built"). Copy rules at the edition level
choose by format or source, never one exact file, so they don't cover it.
- **Schema:** `copy_preference.release_id` (NULL = every edition); one pin per (user, recording,
  edition), by a unique index on `ifnull(release_id, 0)`. Release merges re-point it (a twin pin
  on the survivor wins; the other is kept in the undo log).
- **API:** `PUT /api/copy-pins/{recording} {copy, edition?}`; `DELETE …?edition=`; `GET` lists
  `edition` (null = every edition). An edition must hold the recording (400 otherwise). Copy lists
  gain `pinned_on`: the editions this copy is pinned on (`pinned` stays the every-edition pin).
- **Client:** `Api::set_copy_pin(recording, edition, copy)`. Sync is unchanged: a `copy_pin`
  change of the recording.

_Updated in [session-009](../memory/sessions/session-009-2026-12-10.md) — 2026-12-10 (per-edition pins)._

_Updated in [session-008](../memory/sessions/session-008-2026-12-10.md) — 2026-12-10 (designed from the owner's answers)._
