#!/bin/sh
# Stands in for cyanrip in the tests of `discs`. Its drive is a folder with `info.txt`, `rip.log` and `song.flac`.
what=copy
while [ $# -gt 0 ]; do
  case "$1" in
    -I) what=info ;;
    -f) what=offset ;;
    -d) shift; drive=$1 ;;
  esac
  shift
done
[ -n "$drive" ] || exit 0
echo "$what" >> "$drive/asked"
case "$what" in
  info) cat "$drive/info.txt" ;;
  offset) echo "Drive offset of +6 found (confidence: 30)!" ;;
  copy)
    mkdir tracks
    for n in 1 2; do
      printf 'Ripping and encoding track %s, progress - 50.00%%, ETA - 1s, errors - %s\r' "$n" "$((n - 1))"
      cp "$drive/song.flac" "tracks/$n.flac"
    done
    cp "$drive/rip.log" tracks/rip.log
    ;;
esac
