# Settings

Every setting chorus keeps in its database: those of a person and those of the server. It is for users, administrators and
client developers.

What the server needs before it can open the database, and what decides who may sign in, stays on the command line, in
the environment or in `chorusd.toml`. Those options are in [Deployment](../DEPLOY.md) and
[Authentication](AUTH.md#deployment-modes). **Why:** a browser session must not be able to change the rules that govern it.

## A person's settings

`GET` and `PATCH /api/me/settings`, scope `library`. They hold on every device of the person, and a change reaches the
others through [Sync](SYNC.md).

| Setting | Default | Meaning |
|---|---|---|
| `show_hidden` | `false` | Show songs, albums and artists that a curator hid |
| `stream_quality` | Wi-Fi `original`, mobile `normal` | How songs are sent; see [Playback quality](#playback-quality) |
| `shuffle_algorithm` | `spread` | How a queue is shuffled: `pure`, `spread` or `weighted` ([Shuffle](SHUFFLE.md)) |
| `keep_playing` | `false` | When the last song of the queue starts, go on as a [radio](RADIO.md) |
| `songs_to_try` | `both` | Whose songs come first among the [songs to try](DISCOVERY.md): `familiar` artists', `new` ones', or `both` as they were found |
| `reviewers` | none | The [magazines](DISCOVERY.md#magazines) whose praised albums are suggested, a list of names |
| `lb_weeklies` | `false` | Bring in the playlists ListenBrainz makes for the person |
| `like_owns` | `false` | Loving a streamed song also downloads it. Only for people who may curate |

## Playback quality

`stream_quality` holds one preset for Wi-Fi and one for mobile data:

| Preset | Sends |
|---|---|
| `original` | The file as it is |
| `high`, `normal`, `low` | Opus at 192, 128 or 64 kbit/s |
| `mp3_high`, `mp3_normal`, `mp3_low` | MP3 at 320, 192 or 128 kbit/s, for players without Opus |

A file that is already in the format, at or under the bit rate, is sent as it is. Which copy of a song plays is another
question, answered by the [copy rules](COPY-RULES.md).

**One device can differ.** `PUT /api/devices/{id}/stream-quality` with `{"quality": {"wifi": …, "mobile": …}}` overrides
the person's setting on that device; `null` removes the override. A person's browser session may do so for each of their
devices, a device key only for its own.

**What decides, in order:**

1. a download always gets the original;
2. a request that names a format or a bit rate gets that;
3. the device's override;
4. the person's setting.

The network comes from the request's `network` parameter; without it, the Wi-Fi preset counts. OpenSubsonic apps cannot
say their network and get the mobile preset. For such an app on a computer, set an override.

## Server settings

`GET` and `PATCH /api/admin/settings`, scope `admin`; in the web app, Server → Settings.

| Setting | Default | Range | Meaning |
|---|---|---|---|
| `library_read_only` | `false` | | See [Read-only library](#read-only-library) |
| `scan_every_hours` | `0` | 0–8760 | Scan this long after the last scan began; `0` for never |
| `playlist_files` | `true` | | Keep playlists as files too |
| `playlist_dir` | unset | absolute path | Where those files are. Unset: `Playlists/` in the first folder of each member's own library; a guest's aren't written |
| `playlist_sync_secs` | `60` | 1–86400 | How often all playlist files are compared |
| `playlist_import_at_scan` | `true` | | Import playlist files that a scan finds |
| `download_dir` | unset | absolute path inside a library directory | Where downloads go. Unset: the first library directory |
| `download_pattern` | unset | a pattern | How downloaded files are named |
| `download_format` | `original` | `original`, `opus`, `m4a`, `mp3` | What a download is saved as, unless its request says otherwise |
| `path_rules` | unset | | The rules by which files are renamed ([Tags and files](TAGS-AND-RENAMER.md)). Unset: the built-in rules |
| `path_rule_sets` | `[]` | 20 sets | Rules kept under a name (`name`, `rules`), to take up again. They change nothing by themselves |
| `lyrics_lookup` | `true` | | Ask LRCLIB for lyrics a song lacks. `--lrclib false` turns it off regardless |
| `cover_lookup` | `true` | | Ask the Cover Art Archive, Deezer and Apple for [covers](COVER-ART.md) nothing here has. `--cover-art-archive false` turns it off regardless |
| `people_lookup` | `false` | | Read who took part in the albums out of [Discogs' public file](METADATA.md), once a month |
| `invidious_sites` | unset | `https` addresses with a public name | The Invidious sites a YouTube song is asked of while YouTube refuses the server ([Discovery](DISCOVERY.md)), one per line, in order. Seeded by `--invidious` |
| `magazine_lookup` | `true` | | Read what the [music magazines](DISCOVERY.md#magazines) somebody chose praise, once a day |
| `stream_cache_gb` | `25` | 0–100000 | How much streamed music is kept, in GB; `0` keeps none |
| `transcode_cache_mib` | `2048` | 0–100000000 | The cache of converted songs, in MiB |
| `art_cache_mib` | `512` | 0–100000000 | The cache of covers, in MiB |
| `outbox_interval_secs` | `30` | 1–3600 | How often waiting listens are sent on |

The default download pattern is `{source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}`.
`POST /api/downloads/preview` shows what a pattern makes of an example.

- **A change counts at once**, without a restart.
- **Every change is recorded.** The answer holds the last 50 with who made them, and
  `POST /api/admin/settings/history/{id}/undo` takes one back.
- **A value out of range is refused** with `400`, and nothing of the request is stored.

### Options that give the first value

`--outbox-interval-secs`, `--playlist-sync-secs`, `--transcode-cache-mib` and `--art-cache-mib` set the value at the first
start only. After that the stored setting counts, and the log says so when the two differ. `--playlist-sync-secs 0` starts
with `playlist_files` off.

### On the command line

```sh
chorusd settings show
chorusd settings set scan_every_hours 24 --by alice
chorusd settings history
chorusd settings undo <id> --by alice
```

A running server reads a value set this way at its next start. Changes in the web app or over the API count at once.

## Read-only library

With `library_read_only`, chorus writes nothing into the library directories: no playlist files, no tags, no renames, no
downloads. It still scans, plays and imports the playlist files it finds, and playlists live in the database.

`--read-only-library` (`CHORUS_READ_ONLY_LIBRARY`) turns the mode on at each start and locks it. A change that would turn it
off is then refused with `409`, from the web app, the API and the command line alike, until the server starts without the
option. `GET /api/admin/settings` lists what is locked and by which option.

In this mode the server refuses to start if its database, key, caches or import folder are inside a library directory.

**In code:** `chorus_services::library_writes::permit` hands out a `LibraryWrite` token, or none in read-only mode. Every
function that writes to the library asks for one, so a new one cannot forget the check.

## Playlists found by a scan

With `playlist_import_at_scan`, the playlist files in the scanned directories are imported after each scan. They belong to
the administrator whose account is oldest, who can hand them to someone else.

- There is one playlist per name, and a file that did not change is left alone.
- A playlist that was deleted in chorus does not come back.
- chorus's own playlist folder is not imported.

## Adding a setting

| Kind | Where |
|---|---|
| A person's | `SettingKey` and `UserSettings` in `crates/chorus-domain/src/settings.rs` |
| The server's | `ServerSettingKey` and `ServerSettings` in the same file |

A missing row means the default. Values are checked in the domain crate, so the API, the command line and the web app
refuse the same ones.
