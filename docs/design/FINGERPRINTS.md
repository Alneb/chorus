# Audio checksums, fingerprints and moved files

What a file's audio is, whatever its tags say [G-017]; how a file moved outside chorus keeps its
place in the library [G-195]; and asking AcoustID which recording a song sounds like.

**Status: written in session 017, not compiled or run yet.**

## Two facts per file

| Fact | Column | Read by | Answers |
|---|---|---|---|
| Checksum: SHA-256 of the first audio stream's encoded packets | `file.audio_hash` | `ffmpeg -map 0:a:0 -c copy -f hash` | is this the same encoded audio, retagged or moved? |
| Fingerprint: Chromaprint's raw sub-fingerprints (little-endian `u32`, first two minutes) | `copy.fingerprint` | `fpcalc -raw -json` | is this the same recording in another encoding? |

- **Packets, not samples.** Nothing is decoded, so reading costs what the disk costs, and the
  checksum is the same whatever the tags or the Ogg paging. A re-encode has another checksum: that
  question belongs to the fingerprint.
- **Programs, not libraries.** ffmpeg is already needed for transcodes. `fpcalc` is the reference
  Chromaprint: its output is what AcoustID's database holds. rusty-chromaprint (MIT) stays the
  alternative; whether it gives the same bits is not measured (research/09).
- **Read once per file version.** `audio_check` records the size and mtime the facts are about. A
  file that can't be read has a row too, so it is not tried again until it changes. A missing
  *program* is an error of the pass, not of the files: nothing is recorded.
- The background pass reads one file at a time, 100 per round.

## Moved files

After a complete walk of a library directory, the files the index knows and the walk did not find are
*lost*. A path the index doesn't know is compared with them (`scanner/moved.rs`):

1. the same size and the same tags: a lost file with the same name first;
2. else, if a lost file has the same length within 100 ms: the same audio checksum.

A match moves the file's row (`file.path`), so its copy, plays, edits and tag history stay. No match
is a new file, as before.

- **Only when the walk got through:** what is in an unreadable folder is not lost, so it is not a move.
- **From another library directory** too [G-336], after its own: a file of the other one counts as lost when
  it is no longer at its place on the disk. A directory that isn't there or is empty (a disk that isn't mounted)
  has lost nothing. Which directory is scanned first makes no difference.
- **A copy is not a move:** the original is still there, so nothing is lost and nothing matches.
- The second step needs the lost file's checksum to have been read before it vanished.
- It is logged, not journaled: chorus follows what happened on the disk, there is nothing to undo.

## AcoustID

Asked **only when a person asks, for one song** (`m` in the song's Sources popup). The compressed
fingerprint and the length are sent, nothing else. The answer is a list of MusicBrainz recordings with
a score; none is linked until the person links it, through the same route as any other candidate.

- **Off without a key** (`--acoustid-key-file`) and without `--fpcalc`. The user key the service asks
  for from 2027-01-01 is `--acoustid-user-key-file`. Keys are read from files, never stored or logged.
- **Its ids are never identity.** One AcoustID can hold several recordings and one recording several
  AcoustIDs, so the cluster id is dropped and the score is shown as evidence, not as a verdict.
- At most one request per 350 ms (the service allows three a second).

## Surfaces

| Where | What |
|---|---|
| `chorusd serve` | `--audio-checks` (default on: it only reads, and nothing leaves the server), `--audio-check-secs`, `--fpcalc`, `--acoustid-key-file`, `--acoustid-user-key-file` |
| `POST /api/metadata/lookup` | `{"source":"acoustid","recording":"<uuid>"}` |
| client-core | `metadata_lookup` with `recording` |
| TUI | the Sources popup of a song (`M`): `m` asks, `Enter` links |

## Not done

- **Comparing fingerprints with each other** (a transcode proven of its master, remaster against
  original): stored, not compared [G-072].

## Prior art

- **Picard** and **beets' chroma plugin**: fpcalc plus AcoustID, the person (or a distance) decides.
  Taken: the same flow and program. Avoided: looking up whole libraries unasked.
- **Navidrome** follows moved files by a persistent id made from tags, so a file moved and retagged at
  once is lost; hence the second step here.

_Written after session-017 — 2026-12-12._
