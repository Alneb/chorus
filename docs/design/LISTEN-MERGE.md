# Merging listening histories

Two scripts that prepare exports of several services for chorus: one merges listening histories into a single file, the
other converts Spotify playlists. They are for people who move to chorus and have the same years of listening in more
than one place.

You do not need them for a single service: [chorus imports](SINKS-IMPORTS.md#imports) those files directly.

**Why merge first:** the import recognises the same listen within 30 seconds, or within one song length from different
sources. Between services the difference can be larger, for example when a phone sent its listens hours later.

## Formats

| File | Recognised by | How to use it |
|---|---|---|
| ListenBrainz export zip | `listens/<year>/<month>.jsonl` inside | `--lb`, or import directly |
| Older ListenBrainz export | One JSON array | `--lb`, or import directly |
| Last.fm as CSV | The header `uts,utc_time,artist,artist_mbid,album,…` | `--lastfm`; chorus itself does not read it |
| Spotify Extended Streaming History | `Streaming_History_Audio_*.json` | `--spotify`, or import directly |
| Spotify account data, listening | `StreamingHistory_music_*.json` | Not used: only the last year, and part of the extended history |
| Spotify account data, library | `Playlist1.json`, `YourLibrary.json` | The playlist script |
| Exportify playlists | CSV files | The playlist script; chorus also imports such CSV playlists directly |
| SpotMyBackup | JSON with Spotify ids only | The playlist script, which finds the names in the other files |

## Merging listens

```sh
python3 docs/scripts/listen-merge.py \
  --lb listenbrainz.zip --lastfm lastfm.csv --spotify my_spotify_data.zip \
  --out merged
chorusd import listenbrainz alice merged.zip
```

Every input may be given several times. `--lastfm-old` takes older Last.fm files: they add no listens, only the names
Last.fm has corrected since.

| Output | Content |
|---|---|
| `merged.zip` | All listens in ListenBrainz's format, with ListenBrainz's loves and hates |
| `merged.report.json` | Rows, matches and dropped rows per source |
| `merged.aliases.json` | Old and new spellings of artists |
| `merged.merges.txt` | The less obvious merges, to check |

Import the merged file into an account without imports of the same sources.

### Rules

1. **Start times.** Spotify gives the end of a play, so its start is the end minus the time played.
2. **The same listen in two sources** has the same title, a compatible artist, and starts within 5 minutes (ListenBrainz
   and Last.fm) or 10 minutes (Spotify and a scrobbler). Matches are one to one, the nearest first, so a song on repeat
   stays several listens.
3. **The merged listen** takes each fact from the best source: ListenBrainz, then Last.fm, then Spotify. It keeps the names
   of all its sources.
4. **Listens only Spotify has** follow the [listen rule](SCROBBLES.md#what-counts-as-a-listen). If the length of the song is
   not known, 30 seconds are enough.
5. **A second look** within the merged list joins what the first missed: scrobblers that stamp the end of a song, and
   titles that differ only in a suffix such as "Remastered".
6. **One play reported twice**, whatever the source, is joined: the same song starting again before half of it could have
   played, two names in the same second, and two Last.fm scrobbles one song length apart with a single play at Spotify.

Titles are compared without case, accents and punctuation. Scripts other than Latin are kept.

Spotify's IP address, user agent and user name are not copied.

## Converting Spotify playlists

```sh
python3 docs/scripts/spotify-playlists-to-jspf.py \
  --exportify 2026=exportify.zip --account 2026=my_spotify_data.zip --out playlists
```

| Option | Input, each as `LABEL=PATH` except `--history` |
|---|---|
| `--exportify` | Exportify's zip or CSV files |
| `--account` | Spotify's account data |
| `--spotmybackup` | A SpotMyBackup file |
| `--history` | An extended streaming history, to find names |

| Output | Content |
|---|---|
| `latest/` | The newest version of each playlist. Those missing from the newest export are in `Spotify (deleted)/` |
| `history/<label>/` | Every version |
| `likes/` | The newest liked songs, as a playlist |
| `index.json` | What was written |

Copy `latest/` and `likes/` into a library directory and [scan](API-CURATION.md#scans). chorus keeps one playlist per name,
ignoring case, so a second one of the same name gets a number.
