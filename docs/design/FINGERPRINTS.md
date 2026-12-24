# Audio checksums and fingerprints

How chorus recognises a file by its audio, whatever its tags say: following moved files, and asking AcoustID which
recording a song sounds like. For administrators and developers.

## Two facts per file

| Fact | Column | Read with | Answers |
|---|---|---|---|
| Checksum: SHA-256 of the first audio stream's encoded packets | `file.audio_hash` | `ffmpeg` | Is this the same encoded audio, retagged or moved? |
| Fingerprint: Chromaprint, of the first two minutes | `copy.fingerprint` | `fpcalc` | Is this the same recording in another encoding? |

- The checksum doesn't decode the audio, so it is cheap, and new tags don't change it, except in a Monkey's Audio
  file, where `ffmpeg` counts the tag as sound. A re-encoded file has another checksum.
- Both are read once per version of a file, in the background, one file at a time. `audio_check` remembers the size and
  time they were read for. A file that can't be read isn't tried again until it changes.
- When `ffmpeg` or `fpcalc` is missing, the pass reports it and marks no file as unreadable.

## Moved files

After a complete walk of a library directory, a file that the library knows but the walk didn't find is *lost*. Each new
path is compared with the lost files:

1. the same size and the same tags; a lost file with the same name is tried first;
2. otherwise, a length within 100 ms and the same audio checksum.

A match keeps the file's entry and changes its path, so plays, marks, edits and history stay. Without a match it is a new
file.

- **Unreadable folders lose nothing.** A move is only seen when the walk was complete.
- **Between library directories** it works too. A directory that is missing or empty, such as a disk that isn't mounted,
  counts as having lost nothing.
- **A copy is not a move:** the original is still there.
- The second step needs a checksum that was read before the file moved.

Moves that chorus makes itself are described in [Tags and files](TAGS-AND-RENAMER.md#moves).

## AcoustID

AcoustID is asked about one song when a person asks and, only with `--identify-untagged`, in the background about
[files without tags](TAGS-AND-RENAMER.md#files-without-tags) that no source knows by name. The fingerprint and the length
are sent, nothing else. The answer is a list of MusicBrainz recordings with a score. None is linked, and no tag is
written, until a person says so.

- It needs an application key (`--acoustid-key-file`) and `--fpcalc`. From 2027-01-01 the service also requires a user key
  (`--acoustid-user-key-file`).
- To a person who asks, the score is shown as evidence, not as a verdict. AcoustID's own ids aren't kept, because one of them can stand for
  several recordings.
- At most one request is sent per 350 ms.

## Settings and interfaces

| Option | Default | Meaning |
|---|---|---|
| `--audio-checks` | on | Read checksums and fingerprints in the background. Nothing leaves the server |
| `--audio-check-secs` | 900 | Seconds between passes |
| `--fpcalc` | none | The `fpcalc` program. Without it there are no fingerprints |
| `--acoustid-key-file`, `--acoustid-user-key-file` | none | Files holding the keys |
| `--identify-untagged` | off | Ask AcoustID and Discogs about files without tags, without a person asking |

| Where | What |
|---|---|
| `POST /api/metadata/lookup` | `{"source": "acoustid", "recording": "<uuid>"}` |
| Terminal app | The Sources popup of a song (`M`): `m` asks, `Enter` links |

## Limitations

- Fingerprints are stored but not compared with each other, so a remaster isn't told from an original by its sound.
