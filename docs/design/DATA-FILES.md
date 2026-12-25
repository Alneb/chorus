# Data files

How to make and renew chorus's optional data files. For administrators. chorus runs without any of them.

| File | Gives | Made from | Option |
|---|---|---|---|
| Map of music | [Radios](RADIO.md#the-map-of-music) more artists to go to, and new songs; [artists suggested](DISCOVERY.md#similar-taste) by similar taste | ListenBrainz's and MusicBrainz's public data | `--music-map`, `CHORUS_MUSIC_MAP`; or named `music-map.db` in the catalogue's folder |
| Song file | [Songs to try](DISCOVERY.md#song-file) without a ListenBrainz account | ListenBrainz's public data | `--song-map`, `CHORUS_SONG_MAP`; or named `song-map.db` beside the map or in the catalogue's folder |
| [Catalogue](CATALOGUE.md) | ISRCs, albums, genres and pictures of Spotify's songs | A public copy of Spotify's metadata | `--catalogue`, `CHORUS_CATALOGUE` |

Nothing of your server goes into them, and making them sends nothing about you.

## Make them

The chorus image holds the scripts. The first run installs what they need into the work folder.

```bash
podman run --rm --user 0 --entrypoint chorus-data -e UV_CACHE_DIR=/work/.uv \
  -v /srv/chorus-files:/work ghcr.io/alneb/chorus map /work/map /work/map.db
```

This makes the map and, beside it, the song file `song-map.db`.

`catalogue` in the place of `map` takes the options of `catalogue-prepare.py`, for example
`catalogue --min-popularity 10 --work /work/catalogue --extras`. From a checkout, `docs/scripts/chorus-data` does the
same with [uv](https://docs.astral.sh/uv/), when `CHORUS_DATA_SCRIPTS` is `docs/scripts`.

| | Map | Song file | Catalogue |
|---|---|---|---|
| Download | About 120 GB for all files, 0.5 GB for each with `--files` | The map's; alone about 20 GB for its 40 files | About 6.5 GB of tracks, and the smaller tables |
| Disk while it runs | About 10 GB | The same | Twice the finished file |
| Building, with 2 cores | About 3 hours from all files | 9 minutes | |
| Memory | About 4 GB for 60 files, 5 GB for all | 4 GB | |
| Result | 0.3 GB from 48 files | 125 MB: 491,000 songs from 15,000 people | 5 GB from popularity 10, 19 GB from popularity 1 |

All can be stopped and started again: they go on where they were. `--files 60` is enough for a good map and takes a
quarter of the time.

The song file alone, from listens that are counted already: `song-map.py build WORK song-map.db`. It takes 40 files of them;
[more brought nothing](DISCOVERY.md#song-file).

Then mount the folder read-only into chorus and set the option.

## Renew them

**The map and the song file.** Run the same command again, by a timer, every three months. What people
listen to together changes slowly, so more often brings little.

1. It asks ListenBrainz which full export is the newest. When both files are already made from that one, it
   ends at once. When only the song file is missing, 40 files of listens are fetched again and the map stays.
2. It makes whole new files. The old ones stay in use meanwhile.
3. A new file with fewer than four fifths of the artists, songs or listeners of the old one isn't used: something went wrong
   with the data. The command fails and says where the file is.
4. Else it takes the old one's place in one step. The running server uses it from the next radio or day's list on, without a restart.

There is no way to add only what is new: each export has other people in other files.

**The catalogue.** Its source is a snapshot that is published now and then, not a feed. Make a new file when there is a
newer snapshot, and change the option to its name.

## Limitations

- The map needs about 4 GB of memory for 60 files, and more for all 256.
- A map file on a network disk whose clock is wrong may be taken up late.
