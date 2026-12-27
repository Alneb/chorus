#!/bin/bash
# The Kotlin app walked through on an emulator, against a real server [G-448]:
#   apps/android/walk/run.sh IMAGE APK [STEP... | PART/PARTS]
# IMAGE is a chorusd image; the emulator is already up (adb sees it). Its library is made here, and no outside
# service is asked. Pictures and words of every screen go to apps/android/walk/shots.
set -euo pipefail
image=${1:?an image of chorusd} apk=${2:?the debug APK}
shift 2
here=$(cd "$(dirname "$0")" && pwd)
engine=$(command -v docker || command -v podman)
name=chorus-walk-$$
port=4670
work=$(mktemp -d)
cleanup() {
  "$engine" logs "$name" > "$here/shots/server.log" 2>&1 || true
  "$engine" rm -f "$name" > /dev/null 2>&1 || true
  "$engine" run --rm -v "$work:/work" --security-opt label=disable --user 0 --entrypoint rm "$image" -rf /work/data /work/music /work/own > /dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
mkdir -p "$work/music" "$work/data" "$work/own" "$here/shots"
chmod 777 "$work" "$work/music" "$work/data" "$work/own"
run=("$engine" run --security-opt label=disable -v "$work/music:/music" -v "$work/data:/data")
"${run[@]}" --rm -v "$here/library.sh:/library.sh:ro" --entrypoint sh "$image" /library.sh /music
"${run[@]}" --rm -v "$here/own.sh:/own.sh:ro" -v "$work/own:/own" --entrypoint sh "$image" /own.sh /own
"${run[@]}" --rm --entrypoint chorusd "$image" user add owner --admin > /dev/null
echo demo-password | "${run[@]}" --rm -i --entrypoint chorusd "$image" user passwd owner --password-stdin > /dev/null
# Some plays of long ago, of songs that aren't here: the history has something to look through, the other pages don't change.
i=0
for song in "Glass Ferry|Slow Tide" "Paper Café|Northern Tram" "Glass Ferry|Low Water" "Wren & Salt|Hollow Bell"; do
  i=$((i + 1))
  printf '{"listened_at":%d,"track_metadata":{"artist_name":"%s","track_name":"%s"}}\n' $((1700000000 + i * 90000)) "${song%|*}" "${song#*|}"
done > "$work/plays.jsonl"
"${run[@]}" --rm -v "$work/plays.jsonl:/plays.jsonl:ro" -e CHORUS_MUSICBRAINZ=false --entrypoint chorusd "$image" import listenbrainz owner /plays.jsonl > /dev/null
# A small map of music (docs/design/RADIO.md), so that a radio is one: everybody of the library, and one more band.
python3 "$here/../../../docs/scripts/small-map.py" "$work/map.db" "Harbour Lights" "The Quiet Mile" 東京カーブ Marrow "Tin Orchard" "Glass Ferry"
chmod 644 "$work/map.db"
"${run[@]}" -d --name "$name" -v "$work/own:/own" -v "$work/map.db:/map.db:ro" -e CHORUS_MUSIC_MAP=/map.db -p "127.0.0.1:$port:4533" \
  -e CHORUS_INSECURE_COOKIES=true -e CHORUS_PUBLIC_URL="http://10.0.2.2:$port" \
  -e CHORUS_MUSICBRAINZ=false -e CHORUS_WIKIDATA=false -e CHORUS_SIMILAR_ARTISTS=false -e CHORUS_LRCLIB=false -e CHORUS_GENIUS=false \
  -e CHORUS_DISCOVER=false "$image" > /dev/null
for _ in $(seq 60); do
  [ "$(curl -s -m 2 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$port/api/me" || true)" = 401 ] && break
  sleep 1
done
"${run[@]}" --rm --user 0 --entrypoint chmod "$image" -R a+rwX /data
python3 "$here/guess.py" "$work/data/chorus.db"
python3 "$here/map.py" "$work/data/chorus.db"

# An emulator that has just started may have no network for a minute or two, and now and then none until it is switched.
reached=
for i in $(seq 240); do
  if adb shell ping -c 1 -W 1 10.0.2.2 > /dev/null 2>&1; then reached=yes; break; fi
  case "$i" in
    45 | 135) adb shell svc wifi disable; sleep 2; adb shell svc wifi enable ;;
    90 | 180) adb shell cmd connectivity airplane-mode enable; sleep 2; adb shell cmd connectivity airplane-mode disable ;;
  esac
  sleep 1
done
[ -n "$reached" ] || echo "::warning::the emulator has no network after four minutes"

# Still pictures: no animation to wait for, and no keyboard over the page.
for scale in window_animation_scale transition_animation_scale animator_duration_scale; do adb shell settings put global $scale 0; done
adb shell settings put secure show_ime_with_hard_keyboard 0
# The keyboard's "Try out your stylus" tour came over a dialog and took what was typed.
adb shell settings put secure stylus_handwriting_enabled 0
adb uninstall org.chorus.android.debug > /dev/null 2>&1 || true
adb install "$apk"
adb shell pm grant org.chorus.android.debug android.permission.POST_NOTIFICATIONS || true
for album in "Paper Birds" Kites; do adb push "$work/own/$album" /data/local/tmp/; done
# What stops and starts the server, for the step in which it is updated.
export WALK_SERVER="$engine $name"
# Where a step writes what a streaming service would have led to (found.py).
export WALK_DB="$work/data/chorus.db"
walk=walk.py
if [ "${1:-}" = tv ]; then
  walk=tv.py; shift
  adb shell wm size 1920x1080; adb shell wm density 320; adb shell settings put global chorus_tv 1
fi
python3 "$here/$walk" "http://10.0.2.2:$port" "$here/shots" "$@"
