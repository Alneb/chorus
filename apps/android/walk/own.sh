#!/bin/sh
# Music that only the phone has, for the walk to upload. Runs inside the chorusd image, which has ffmpeg:  own.sh DIR
set -eu
song() { # album, number, title
  mkdir -p "$1/$2"
  ffmpeg -nostdin -v error -f lavfi -i "sine=frequency=$((200 + $3 * 37)):duration=20" -c:a flac -metadata artist="Paper Sailors" \
    -metadata album_artist="Paper Sailors" -metadata album="$2" -metadata track="$3" -metadata title="$4" "$1/$2/0$3 $4.flac"
}
song "$1" "Paper Birds" 1 "Fold"
song "$1" "Paper Birds" 2 "Crease"
song "$1" Kites 3 "String"
ffmpeg -nostdin -v error -f lavfi -i "color=c=0x3a7d44:s=600x600" -frames:v 1 "$1/Paper Birds/cover.jpg"
