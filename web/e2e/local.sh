#!/bin/bash
# The same flows as run.sh without an image: this checkout's own debug server and pages, headless.
#   web/e2e/local.sh [names]     `names`: a pattern, such as "words of a song"
# Needs target/debug/chorusd (cargo build -p chorus-server), ffmpeg and playwright's chromium. Everything is
# made in a new folder and taken away again; the server sees none of this computer's settings.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
names=${1:-.}
# Only the files with such a flow: one whose flows are all left out starts its browser anyway, and never ends.
mapfile -t files < <(grep -lE "^void test\(\"[^\"]*($names)" "$root"/web/e2e/*.test.ts)
[ ${#files[@]} -gt 0 ] || { echo "no flow is called \"$names\"" >&2; exit 2; }
port=${CHORUS_E2E_PORT:-4711}
web=$((port + 1))
work=$(mktemp -d)
server=
vite=
cleanup() {
  status=$?
  [ -z "$vite" ] || kill "$vite" 2> /dev/null || true
  [ -z "$server" ] || kill "$server" 2> /dev/null || true
  [ $status = 0 ] || tail -n 20 "$work/server.log" 2> /dev/null | cut -c1-300 || true
  rm -rf "$work"
}
trap cleanup EXIT
mkdir -p "$work/music" "$work/data" "$work/home"

# The library run.sh makes, here.
sed -n "/^cat > .*SONGS'/,/^SONGS\$/p" "$root/web/e2e/run.sh" | sed "1d;\$d;s#/music/#$work/music/#g" > "$work/songs.sh"
sh "$work/songs.sh"

# In a process of its own, so that stopping it stops the server.
chorusd() {
  exec env -i HOME="$work/home" PATH="$PATH" CHORUS_DB="$work/data/chorus.db" CHORUS_LIBRARY="$work/music" \
    CHORUS_LISTEN="127.0.0.1:$port" CHORUS_PUBLIC_URL="http://127.0.0.1:$web" \
    CHORUS_MUSICBRAINZ=false CHORUS_WIKIDATA=false CHORUS_SIMILAR_ARTISTS=false CHORUS_LRCLIB=false CHORUS_GENIUS=false CHORUS_DISCOVER=false \
    "$root/target/debug/chorusd" "$@"
}
(chorusd user add tester --admin) > /dev/null
(chorusd user add friend --share) > /dev/null
for who in tester friend; do echo "$who-password" | (chorusd user passwd "$who" --password-stdin) > /dev/null; done
chorusd serve --scan > "$work/server.log" 2>&1 &
server=$!
(cd "$root/web" && CHORUS_SERVER="http://127.0.0.1:$port" exec node node_modules/vite/bin/vite.js --port "$web" --strictPort --host 127.0.0.1) > "$work/vite.log" 2>&1 &
vite=$!
for _ in $(seq 30); do
  kill -0 "$server"
  # Vite runs once for a folder: another one here (a preview left open) ends this one at once.
  kill -0 "$vite" 2> /dev/null || { cut -c1-300 "$work/vite.log" | head -n 5 >&2; exit 1; }
  curl -s -m 2 -o /dev/null "http://127.0.0.1:$web/" && grep -q "scan" "$work/server.log" && break
  sleep 1
done
# The scan of nine short files ends within this.
sleep 5
CHORUS_E2E_URL="http://127.0.0.1:$web" CHORUS_E2E_SHOTS="${CHORUS_E2E_SHOTS:-$root/web/e2e/shots}" \
  node --test --test-concurrency=1 --test-name-pattern="$names" "${files[@]}"
