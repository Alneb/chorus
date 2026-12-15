# How others decide that two things are the same song or album

Read 2026-12-15 in the projects' own sources (default branches), for
[REFACTOR-identification.md](../REFACTOR-identification.md). Numbers are theirs; no code was copied.
Earlier surveys: [09-identity-prior-art.md](09-identity-prior-art.md) (identity models),
[design/SCROBBLES.md §Matching](../design/SCROBBLES.md) (ListenBrainz's mapper).

| Project | What is compared, and how much it weighs | When it doesn't ask |
|---|---|---|
| **beets** (MIT), [`config_default.yaml`](https://github.com/beetbox/beets/blob/master/beets/config_default.yaml) | A distance of penalties: album and track ids 5, artist, album and track title 3, track length, track artist and the tracks together 2, year, medium and track index 1, country, label and catalogue number 0.5. Lengths are free up to 10 s apart and worst at 30 s | Distance under 0.04 is a strong match; under 0.25 a medium one. An album with missing or extra tracks is never better than medium |
| **MusicBrainz Picard** (GPL-2.0-or-later), [`metadata.py`](https://github.com/metabrainz/picard/blob/master/picard/metadata.py) | Title 22, album 12, length 8, artist and track number 6, total tracks and disc number 5, total discs 4 | A similarity threshold the user sets |
| **Lidarr** (GPL-3.0), [`Distance.cs`](https://github.com/Lidarr/Lidarr/blob/develop/src/NzbDrone.Core/MediaFiles/TrackImport/Identification/Distance.cs) | beets' weights, with the recording id at 10; a known fingerprint counts as the id | Album distance up to 0.20 and track distance up to 0.40, else the import waits for a person |
| **Navidrome** (GPL-3.0), [`configuration.go`](https://github.com/navidrome/navidrome/blob/master/conf/configuration.go) | Nothing is scored: an album or track is its persistent id, a list of tags the admin may change (`PID.Album`, `PID.Track`) | Never asks |

## What chorus takes

- **The track list is the evidence** (beets, Lidarr): title, artist and every track agreeing is an
  answer, however few tracks there are. chorus asked about albums of one song until 2026-12-15.
- **An incomplete album is never a sure match** (beets' `max_rec`): chorus keeps that, every one of
  our tracks has to be in the record.
- **Length differences are free up to a point**: ours is tighter (2 s, and 5 s with another reason),
  since a merge here changes the library, not only tags.
- **None of the four weighs how popular a candidate is.** chorus's stream matcher did, a little; it no
  longer does.

## What none of them has

A rule for a **concert recording whose title doesn't say so**, or for **compilations**, between two
songs of one library: they match files to a database, where the release answers it. chorus compares
what it has, so it reads both from the albums a recording is on
([REFACTOR-identification.md §2](../REFACTOR-identification.md)).

_Written in [session-020](../memory/sessions/session-020-2026-12-14.md) — 2026-12-15._
