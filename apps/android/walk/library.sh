#!/bin/sh
# The walk's library: a minute of tone a song, with tags, covers and words. Runs inside the chorusd image, which
# has ffmpeg:  library.sh DIR
set -eu
lib=$1
n=0
album() { # artist, album, year, genre, composer, the first song's title
  d="$lib/$1/$2"; mkdir -p "$d"
  n=$((n + 1))
  ffmpeg -nostdin -v error -f lavfi -i "color=c=0x$(printf '%06x' $((n * 2468013 % 16777215))):s=600x600" -frames:v 1 "$d/cover.jpg"
  i=0
  for title in "$6" Harbour Signal Lantern Drift; do
    i=$((i + 1))
    # The last album has two discs.
    disc=1 track=$i
    if [ "$2" = Rust ] && [ "$i" -gt 3 ]; then disc=2 track=$((i - 3)); fi
    ffmpeg -nostdin -v error -f lavfi -i "sine=frequency=$((180 + n * 60 + i * 11)):duration=60" -af "tremolo=f=0.2:d=0.8" -c:a flac \
      -metadata artist="$1" -metadata album_artist="$1" -metadata album="$2" -metadata date="$3" -metadata genre="$4" \
      -metadata composer="$5" -metadata track="$track" -metadata disc="$disc" -metadata title="$title" "$d/0$i $title.flac"
  done
}
album "Harbour Lights" "First Light" 1994 Ambient "Ada Moor" Morning
album "Harbour Lights" "Second Wind" 1999 Ambient "Ada Moor" Morning
album "The Quiet Mile" "Long Road" 2007 Folk "Tom Rill" Morning
album "東京カーブ" "夜の電車" 2015 Electronic "東京カーブ" 星の道
album "Marrow" "Bone Dry" 1971 Rock "Ada Moor" Morning
album "Tin Orchard" "Rust" 2021 Jazz "Tom Rill" Morning
for s in $(seq 10 58); do echo "[00:$s.00]Line number $s of the morning"; done > "$lib/Harbour Lights/First Light/01 Morning.lrc"
sed -i '1i [00:00.50]Line number 1 of the morning' "$lib/Harbour Lights/First Light/01 Morning.lrc"
printf '[00:01.00]星の道を歩く\n[00:05.00]夜の電車が来る\n[00:09.00]Plain words here\n' > "$lib/東京カーブ/夜の電車/01 星の道.lrc"
# A playlist from elsewhere, with two songs the library doesn't have: the last gets a best guess (guess.py).
printf '%s\n' '#EXTM3U' '#PLAYLIST:From elsewhere' '#EXTINF:60,Harbour Lights - Morning' 'Harbour Lights/First Light/01 Morning.flac' \
  '#EXTINF:211,Glass Ferry - Slow Tide' 'lost/Slow Tide.flac' '#EXTINF:60,Marrow - Signal' 'Marrow/Bone Dry/03 Signal.flac' \
  '#EXTINF:187,Glass Ferry - Low Water' 'lost/Low Water.flac' > "$lib/From elsewhere.m3u8"
