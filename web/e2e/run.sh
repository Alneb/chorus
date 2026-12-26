#!/bin/bash
# The web's main flows in a real browser, against a real server [G-452]:
#   web/e2e/run.sh <chorusd image>          the pages inside the image (what CI runs)
#   CHORUS_E2E_WEB=1 web/e2e/run.sh <image>  the pages of this checkout (Vite), that image's server
#   CHORUS_E2E_ONLY="lists of downloads"      only the tests whose name has this
# The library is made here: a few seconds of tone a song. Nothing is asked of any outside service.
set -euo pipefail
image=${1:?an image of chorusd}
here=$(cd "$(dirname "$0")" && pwd)
engine=$(command -v podman || command -v docker)
work=$(mktemp -d)
name=chorus-e2e-$$
port=${CHORUS_E2E_PORT:-4610}
vite=
cleanup() {
  status=$?
  [ $status = 0 ] || "$engine" logs --tail 40 "$name" 2>&1 | cut -c1-300 || true
  "$engine" rm -f "$name" > /dev/null 2>&1 || true
  [ -z "$vite" ] || kill "$vite" 2> /dev/null || true
  "$engine" run --rm -v "$work:/work" --security-opt label=disable --user 0 --entrypoint rm "$image" -rf /work/data /work/music > /dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
mkdir -p "$work/music" "$work/data"
chmod 777 "$work/music" "$work/data"

# Five artists, as a radio needs; a song's number is its pitch, so that no two sound the same.
cat > "$work/songs.sh" <<'SONGS'
n=0
song() { # artist, album, year, number, title, seconds
  n=$((n + 1)); mkdir -p "/music/$1/$2"
  ffmpeg -nostdin -v error -f lavfi -i "sine=frequency=$((200 + n * 40)):duration=$6" -c:a libopus -b:a 48k \
    -metadata artist="$1" -metadata album_artist="$1" -metadata album="$2" -metadata date="$3" -metadata track="$4" -metadata title="$5" \
    "/music/$1/$2/0$4 $5.opus"
}
song "The Testers" "First Light" 2001 1 "Morning" 40
song "The Testers" "First Light" 2001 2 "Noon" 41
song "The Testers" "First Light" 2001 3 "Evening" 42
song "The Testers" "First Light" 2001 4 "Midnight" 43
song "The Testers" "Second Wind" 2004 1 "Gust" 44
song "The Testers" "Second Wind" 2004 2 "Calm" 45
song "Ana Sample" "Lo fi" 2010 1 "Tape" 46
song "Ana Sample" "Slow" 2012 1 "Drift" 420
song "Ana Sample" "Slow" 2012 2 "Shore" 47
song "Birch Row" "Fence" 2015 1 "Gate" 48
song "Copper Kin" "Wire" 2016 1 "Spool" 49
song "Dell" "Low" 2017 1 "Brook" 50
# Names that press on a page: long ones, one long word, other scripts.
song "The Very Long Name of an Orchestra That Never Fits on a Single Line of Any Screen" "An Album Whose Title Goes On and On, Live at the Old Town Hall (Anniversary Edition)" 2008 1 "A Song With a Title So Long That Every Row Has to Cut It Somewhere (Live, 2011 Remaster)" 51
song "Donaudampfschifffahrtsgesellschaftskapitan" "Rindfleischetikettierungsuberwachungsaufgabe" 2015 1 "Kraftfahrzeughaftpflichtversicherungsgesellschaft" 52
song "東京カーブ" "夜の地図" 2019 1 "雨の交差点で君を待っている" 53
SONGS
run=("$engine" run --security-opt label=disable -v "$work/music:/music" -v "$work/data:/data")
"${run[@]}" --rm -v "$work/songs.sh:/songs.sh:ro" --entrypoint sh "$image" /songs.sh

if [ -n "${CHORUS_E2E_WEB:-}" ]; then web=$((port + 1)); else web=$port; fi
"${run[@]}" --rm --entrypoint chorusd "$image" user add tester --admin > /dev/null
"${run[@]}" --rm --entrypoint chorusd "$image" user add friend --share > /dev/null
for who in tester friend; do
  echo "$who-password" | "${run[@]}" --rm -i --entrypoint chorusd "$image" user passwd "$who" --password-stdin > /dev/null
done
python3 "$here/../../docs/scripts/small-map.py" "$work/map.db" "The Testers" "Ana Sample" "Birch Row" "Copper Kin" Dell "Far Away"
chmod 644 "$work/map.db"
"${run[@]}" -d --name "$name" -v "$work/map.db:/map.db:ro" -e CHORUS_MUSIC_MAP=/map.db -p "127.0.0.1:$port:4533" \
  -e CHORUS_PUBLIC_URL="http://127.0.0.1:$web" \
  -e CHORUS_MUSICBRAINZ=false -e CHORUS_WIKIDATA=false -e CHORUS_SIMILAR_ARTISTS=false -e CHORUS_LRCLIB=false -e CHORUS_GENIUS=false \
  -e CHORUS_DISCOVER=false "$image" > /dev/null
for _ in $(seq 60); do
  [ "$(curl -s -m 2 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$port/api/me" || true)" = 401 ] && break
  sleep 1
done
# "Fence" streams too, as if somebody had opened it at a service: it is the album a guest can be told of.
"$engine" exec --user 0 "$name" chmod -R a+rwX /data
python3 "$here/streamed.py" "$work/data/chorus.db" Gate
if [ -n "${CHORUS_E2E_WEB:-}" ]; then
  (cd "$here/.." && CHORUS_SERVER="http://127.0.0.1:$port" exec npx vite --port "$web" --strictPort --host 127.0.0.1) > "$work/vite.log" 2>&1 &
  vite=$!
  for _ in $(seq 30); do curl -s -m 2 -o /dev/null "http://127.0.0.1:$web/" && break; sleep 1; done
fi
# Only the files with such a test: one whose tests are all left out never ends.
mapfile -t files < <(grep -lE "^( )*void test\\([\"\`][^\"\`]*(${CHORUS_E2E_ONLY:-.})" "$here"/*.test.ts)
CHORUS_E2E_URL="http://127.0.0.1:$web" CHORUS_E2E_SHOTS="${CHORUS_E2E_SHOTS:-$here/shots}" \
  node --test --test-concurrency=1 --test-name-pattern="${CHORUS_E2E_ONLY:-.}" "${files[@]}"
