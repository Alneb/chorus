#!/bin/bash
# The README's pictures, of an invented library (library.py) on a real server:
#   docs/scripts/pictures/run.sh IMAGE OUT [APK]
# IMAGE is a chorusd image. Without APK the web app's are taken, headless; with it the Android app's, on the emulator adb sees.
set -euo pipefail
image=${1:?an image of chorusd} out=$(mkdir -p "${2:?a folder for the pictures}" && cd "$2" && pwd) apk=${3:-}
here=$(cd "$(dirname "$0")" && pwd)
engine=${ENGINE:-$(command -v docker || command -v podman)}
name=chorus-pictures-$$
port=${PICTURES_PORT:-4675}
work=$(mktemp -d "${PICTURES_TMP:-${TMPDIR:-/tmp}}/pictures.XXXXXX")
cleanup() {
  "$engine" logs "$name" > "$out/server.log" 2>&1 || true
  "$engine" rm -f "$name" > /dev/null 2>&1 || true
  "$engine" run --rm -v "$work:/work" --security-opt label=disable --user 0 --entrypoint rm "$image" -rf /work/data > /dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
python3 "$here/library.py" "$work"
mkdir "$work/data" && chmod 777 "$work" "$work/data"
run=("$engine" run --security-opt label=disable -v "$work/music:/music:ro" -v "$work/data:/data")
quiet=(-e CHORUS_MUSICBRAINZ=false -e CHORUS_WIKIDATA=false -e CHORUS_SIMILAR_ARTISTS=false -e CHORUS_LRCLIB=false -e CHORUS_DISCOVER=false)
"${run[@]}" --rm --entrypoint chorusd "$image" user add owner --admin > /dev/null
echo demo-password | "${run[@]}" --rm -i --entrypoint chorusd "$image" user passwd owner --password-stdin > /dev/null
public=http://127.0.0.1:$port
[ -z "$apk" ] || public=http://10.0.2.2:$port
"${run[@]}" -d --name "$name" -p "127.0.0.1:$port:4533" -e CHORUS_INSECURE_COOKIES=true -e CHORUS_PUBLIC_URL="$public" "${quiet[@]}" "$image" > /dev/null
for _ in $(seq 60); do
  [ "$(curl -s -m 2 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$port/api/me" || true)" = 401 ] && break
  sleep 1
done
node "$here/web.mjs" ready "http://127.0.0.1:$port" < /dev/null
# The plays come after the songs, so that they find them.
"$engine" cp "$work/plays.jsonl" "$name:/tmp/plays.jsonl"
"$engine" exec "$name" chorusd import listenbrainz owner /tmp/plays.jsonl | tail -n 1
if [ -z "$apk" ]; then
  node "$here/web.mjs" "$out" "$public" < /dev/null
else
  python3 "$here/phone_pictures.py" "$public" "$out" "$apk"
fi
