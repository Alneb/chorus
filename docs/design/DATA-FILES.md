# Data files

How to make and renew chorus's two optional data files. For administrators. chorus runs without either of them.

| File | Gives | Made from | Option |
|---|---|---|---|
| Map of music | [Radios](RADIO.md#the-map-of-music) more artists to go to, and new songs; [artists suggested](DISCOVERY.md#similar-taste) by similar taste | ListenBrainz's and MusicBrainz's public data | `--music-map`, `CHORUS_MUSIC_MAP`; or named `music-map.db` in the catalogue's folder |
| [Catalogue](CATALOGUE.md) | ISRCs, albums, genres and pictures of Spotify's songs | A public copy of Spotify's metadata | `--catalogue`, `CHORUS_CATALOGUE` |

Nothing of your server goes into them, and making them sends nothing about you.

## Make them

The chorus image holds the scripts. The first run installs what they need into the work folder.

```bash
podman run --rm --user 0 --entrypoint chorus-data -e UV_CACHE_DIR=/work/.uv \
  -v /srv/chorus-files:/work ghcr.io/alneb/chorus map /work/map /work/map.db
```

`catalogue` in the place of `map` takes the options of `catalogue-prepare.py`, for example
`catalogue --min-popularity 10 --work /work/catalogue --extras`. From a checkout, `docs/scripts/chorus-data` does the
same with [uv](https://docs.astral.sh/uv/), when `CHORUS_DATA_SCRIPTS` is `docs/scripts`.

| | Map | Catalogue |
|---|---|---|
| Download | About 120 GB for all files, 0.5 GB for each with `--files` | About 6.5 GB of tracks, and the smaller tables |
| Disk while it runs | About 10 GB | Twice the finished file |
| Result | 0.3 GB from 48 files | 5 GB from popularity 10, 19 GB from popularity 1 |

Both can be stopped and started again: they go on where they were. `--files 60` is enough for a good map and takes a
quarter of the time.

Then mount the folder read-only into chorus and set the option.

## Renew them

**The map.** Run the same command again, by a timer, every three months. What people listen to together changes slowly, so
more often brings little.

1. It asks ListenBrainz which full export is the newest. When the map is already made from that one, it ends at once.
2. It makes a whole new map. The old one stays in use meanwhile.
3. A new map with fewer than four fifths of the artists or listeners of the old one isn't used: something went wrong
   with the data. The command fails and says where the file is.
4. Else it takes the old one's place in one step. The running server uses it from the next radio on, without a restart.

There is no way to add only what is new: each export has other people in other files.

**The catalogue.** Its source is a snapshot that is published now and then, not a feed. Make a new file when there is a
newer snapshot, and change the option to its name.

## Limitations

- The map needs about 4 GB of memory for 60 files, and more for all 256.
- A map file on a network disk whose clock is wrong may be taken up late.
