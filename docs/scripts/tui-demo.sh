#!/usr/bin/env bash
# Try the chorus TUI in one command: build chorusd and chorus, generate a small tagged library
# (sine tones as Opus files, made by ffmpeg), start a throwaway chorusd on it, register a device,
# and open the TUI against it. Nothing outside a temp dir is touched: the TUI's config, mirror and
# log go to XDG dirs inside it, so your real ~/.config/chorus is never read or written.
#
#   bash docs/scripts/tui-demo.sh            # interactive; q quits, the server stops with it
#   bash docs/scripts/tui-demo.sh --smoke    # headless check: run the TUI in a pseudo-terminal
#                                            # for a few seconds, then verify it synced and drew
#   bash docs/scripts/tui-demo.sh --web      # the web UI instead: prints the address, the user and
#                                            # the password; Ctrl+C stops the server
#   options: --keep (keep the temp dir), --audio device|silent|none (default device),
#            --library DIR (your own music instead of the generated one, strictly read-only:
#            started with --read-only-library, so nothing is written under DIR; implies --keep,
#            so the index survives for the next run with --work)
#            --work DIR (reuse a kept temp dir: no rescan from zero, and the TUI's mirror in
#            DIR/data is kept too, so the second start shows the library at once and only
#            syncs what changed; keep the same CHORUS_DEMO_PORT, the mirror is per server URL)
#            --no-streams (no stream sources: no YouTube Music, SoundCloud, Bandcamp, YouTube)
#            --no-build (use the chorusd and chorus already in the target dir)
#   env: CHORUS_DEMO_PORT (default 4599), CARGO_TARGET_DIR (shared target dir)
#
# Every stream source is on (Discover, and links in playlists): the extractor's Python environment
# is made once with uv, from the repository's lock, in the target dir. --smoke runs without them
# (no network).
#
# Needs ffmpeg (with libopus), curl, uv (streams; without it the demo runs without sources), python3 (--smoke), sqlite3 (--smoke). Builds go through
# capped.sh (the laptop's memory cap) when it is there.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
port="${CHORUS_DEMO_PORT:-4599}"
audio=device
smoke=0
keep=0
library=""
reuse=""
build=1
streams=1
web=0
while (( $# )); do
  case "$1" in
    --smoke) smoke=1; audio=none; streams=0 ;;
    --web) web=1 ;;
    --keep) keep=1 ;;
    --audio) audio="$2"; shift ;;
    --library) library="$(cd "$2" && pwd)"; keep=1; shift ;;
    --work) reuse="$2"; keep=1; shift ;;
    --no-build) build=0 ;;
    --no-streams) streams=0 ;;
    *) echo "tui-demo: unknown option $1" >&2; exit 2 ;;
  esac
  shift
done

say() { printf '\033[1mtui-demo:\033[0m %s\n' "$*" >&2; }
need() { command -v "$1" >/dev/null || { say "needs $1"; exit 1; }; }
need ffmpeg; need curl
(( smoke )) && { need python3; need sqlite3; }

if [[ -n "$reuse" ]]; then work="$reuse"; else work="$(mktemp -d "${TMPDIR:-/tmp}/chorus-tui-demo.XXXXXX")"; fi
server_pid=""
cleanup() {
  [[ -n "$server_pid" ]] && kill "$server_pid" 2>/dev/null && wait "$server_pid" 2>/dev/null || true
  if (( keep )); then say "kept $work"; else rm -rf "$work"; fi
}
trap cleanup EXIT

# --- 1. build -------------------------------------------------------------------------------
target="${CARGO_TARGET_DIR:-$root/target}"
# capped.sh is the owner's local memory cap (not in the public repo); a worktree uses the main
# checkout's copy.
common="$(cd "$root" && git rev-parse --path-format=absolute --git-common-dir 2>/dev/null || echo "$root/.git")"
capped=()
for c in "$here/capped.sh" "$(dirname "$common")/docs/scripts/capped.sh"; do
  [[ -f "$c" ]] && { capped=(bash "$c"); break; }
done
if (( build )); then
say "stage 1/5: building chorusd and chorus (target: $target)"
# No incremental cache: another build in the same target dir (tests, an agent) can delete it
# under us ("failed to move dependency graph").
(cd "$root" && CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$target" "${capped[@]}" cargo build -p chorus-server -p chorus-tui --bins) >&2
else
  say "stage 1/5: not building (--no-build): using the binaries in $target/debug"
fi
chorusd="$target/debug/chorusd"
web_flags=()
if (( web )); then
  need npm
  (( build )) && { say "  building the web UI"; (cd "$root/web" && { [[ -d node_modules ]] || npm ci --no-audit --no-fund; } && npm run --silent build) >&2; }
  web_flags=(--web "$root/web/dist" --insecure-cookies)
fi
chorus="$target/debug/chorus"

# The stream sources. The environment is the lock's exact set, hashes checked by uv.
discover=(--discover false)
if (( streams )); then
  if command -v uv >/dev/null; then
    extract_env="$target/demo-extract-env"
    say "  stream sources: preparing the extractor in $extract_env"
    if UV_PROJECT_ENVIRONMENT="$extract_env" uv sync --project "$root/extract" --frozen --no-dev --no-install-project >&2; then
      # The demo keeps the locked versions: the updater is for a server that stays up.
      discover=(--extract-env "$extract_env" --extract-source "$root/extract/src" --extract-updates false)
    else
      say "  the extractor's environment could not be made: no stream sources in this run"
    fi
  else
    say "  uv not found: no stream sources in this run (install uv, or pass --no-streams)"
  fi
fi

# --- 2. library -----------------------------------------------------------------------------
# Three artists, two albums each, four short tracks each: enough to browse, queue and search.
if [[ -n "$library" ]]; then
  lib="$library"
  say "stage 2/5: using your library $lib (read-only: --read-only-library)"
else
say "stage 2/5: generating a small library in $work/lib"
lib="$work/lib"
n=0
while IFS='|' read -r artist album year; do
  dir="$lib/$artist/$album"
  mkdir -p "$dir"
  ffmpeg -hide_banner -loglevel error -y -f lavfi \
    -i "gradients=size=600x600:n=3:seed=$((n + 7)):c0=0x$(printf '%06x' $((n * 611953 % 16777216))):c1=0xf2c14e:c2=0x1d1836" \
    -frames:v 1 "$dir/cover.jpg"
  for t in 1 2 3 4; do
    n=$((n + 1))
    title="$(printf '%s %s' "$album" "$(sed -n "${t}p" <<< $'Intro\nMorning Tide\nGlass Hours\nCoda')")"
    ffmpeg -hide_banner -loglevel error -y -f lavfi -i "sine=frequency=$((180 + n * 23)):duration=$((20 + t * 5))" \
      -c:a libopus -b:a 64k \
      -metadata title="$title" -metadata artist="$artist" -metadata album_artist="$artist" \
      -metadata album="$album" -metadata date="$year" -metadata track="$t/4" \
      "$dir/0$t.opus"
  done
done <<'EOF'
Aurora Lane|Northern Lights|2019
Aurora Lane|Silver Rooms|2023
Bastian Kolb|Concrete Gardens|2016
Bastian Kolb|Ólafsdóttir Sessions|2021
Cumbia Satélite|Río Abajo|2018
Cumbia Satélite|Fiesta en Órbita|2024
EOF
say "  $n tracks"
fi

# --- 3. server ------------------------------------------------------------------------------
say "stage 3/5: creating the user and a device, starting chorusd on 127.0.0.1:$port"
db=(--db "$work/chorus.db")
if [[ -f "$work/device.txt" ]]; then
  device_out="$(cat "$work/device.txt")"
else
"$chorusd" "${db[@]}" user add owner --admin >&2
(( web )) && printf 'demo-password\n' | "$chorusd" "${db[@]}" user passwd owner --password-stdin >&2
device_out="$("$chorusd" "${db[@]}" device add --user owner --name "demo TUI" --kind chorus_app)"
printf '%s\n' "$device_out" > "$work/device.txt"
fi
device_id="$(awk '/^device /{print $2; exit}' <<< "$device_out")"
api_key="$(awk '/API key:/{print $3; exit}' <<< "$device_out")"
[[ -n "$device_id" && -n "$api_key" ]] || { say "couldn't read the device key from: $device_out"; exit 1; }
scan_flag=(--scan)
if [[ -n "$library" ]]; then
  # A big library scans for minutes: scan first, in the open (progress in $work/scan.log), then
  # serve. Rerunning with --work rescans only what changed.
  say "  scanning $lib (read-only; progress: tail -f $work/scan.log)"
  "$chorusd" "${db[@]}" scan --root "$lib" > "$work/scan.log" 2>&1 || { say "scan failed:"; tail -20 "$work/scan.log" >&2; exit 1; }
  tail -3 "$work/scan.log" >&2
  scan_flag=(--read-only-library)
fi
url="http://127.0.0.1:$port/"
(( web )) && web_flags+=(--public-url "$url")
"$chorusd" "${db[@]}" serve --root "$lib" "${scan_flag[@]}" --playlist-sync-secs 0 "${discover[@]}" "${web_flags[@]}" --listen "127.0.0.1:$port" > "$work/chorusd.log" 2>&1 &
server_pid=$!
for _ in $(seq 1 100); do
  curl -fsS -o /dev/null -H "Authorization: Bearer $api_key" "${url}api/me" 2>/dev/null && break
  kill -0 "$server_pid" 2>/dev/null || { say "chorusd exited:"; cat "$work/chorusd.log" >&2; exit 1; }
  sleep 0.2
done
curl -fsS -o /dev/null -H "Authorization: Bearer $api_key" "${url}api/me" || { say "chorusd never answered"; exit 1; }

if (( web )); then
  say "the web UI is at $url  (user: owner, password: demo-password); Ctrl+C stops it"
  wait "$server_pid"
  exit 0
fi

# --- 4. credentials, as `chorus login` would store them -------------------------------------
say "stage 4/5: storing the device key for the TUI (in $work/config)"
export XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" XDG_STATE_HOME="$work/state"
mkdir -p "$XDG_CONFIG_HOME/chorus"
umask 077
cat > "$XDG_CONFIG_HOME/chorus/credentials.json" <<EOF
{ "$url": { "user": "owner", "device_name": "demo TUI", "device_id": "$device_id", "api_key": "$api_key" } }
EOF

# --- 5. the TUI -----------------------------------------------------------------------------
if (( ! smoke )); then
  say "stage 5/5: opening the TUI (3 = Library, 5 = Discover, Enter opens/plays, ? = help, q = quit)"
  "$chorus" --server "$url" --audio "$audio"
  exit 0
fi

say "stage 5/5 (smoke): running the TUI in a pseudo-terminal for 8 s"
python3 -I - "$chorus" "$url" "$work/screen.txt" <<'PY'
import os, pty, select, signal, struct, sys, termios, fcntl, time
chorus, url, out = sys.argv[1:4]
pid, fd = pty.fork()
if pid == 0:
    os.execv(chorus, [chorus, "--server", url, "--audio", "none", "--no-connect"])
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 32, 110, 0, 0))
buf = b""
def pump(secs):
    global buf
    end = time.time() + secs
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.1)
        if r:
            try:
                buf += os.read(fd, 65536)
            except OSError:
                return
pump(5)
for key in [b"3", b"j", b"\r"]:   # Library, second row, open it
    os.write(fd, key); pump(1)
os.write(fd, b"q"); pump(2)
try:
    _, status = os.waitpid(pid, os.WNOHANG)
except ChildProcessError:
    status = 0
open(out, "wb").write(buf)
alive = False
try:
    os.kill(pid, 0); alive = True; os.kill(pid, signal.SIGKILL)
except ProcessLookupError:
    pass
print(f"bytes drawn: {len(buf)}; quit on q: {not alive}")
sys.exit(1 if alive or len(buf) < 1000 else 0)
PY
mirror="$(find "$work/data/chorus" -name mirror.db | head -n 1)"
docs="$(sqlite3 "$mirror" "SELECT count(*) FROM doc WHERE kind = 'group'")"
say "mirror: $mirror holds $docs albums (expected 6)"
grep -q 'Library' "$work/screen.txt" || { say "FAIL: the Library screen was never drawn"; exit 1; }
grep -q 'Aurora Lane' "$work/screen.txt" || { say "FAIL: no artist on screen"; exit 1; }
[[ "$docs" == 6 ]] || { say "FAIL: expected 6 albums in the mirror"; exit 1; }
if grep -E ' (ERROR|WARN) ' "$work/state/chorus/tui.log" >&2; then say "(warnings above are from the TUI log)"; fi
say "PASS: the TUI started, synced 6 albums into its mirror, drew the library and quit on q"
