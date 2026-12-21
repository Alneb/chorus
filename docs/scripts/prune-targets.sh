#!/usr/bin/env bash
# Prune stale Cargo build output under one or more roots, without breaking a running build.
#
# Why: cargo never deletes old build output. Every dependency/feature/flag change leaves a new
# hash directory behind; in session 012 chorus's target/debug/build held 22 GB of stale ones and
# /home hit 100 %. cargo-sweep was checked first (session 013) and does not fit cargo 1.100: it
# reads target/<profile>/.fingerprint + deps/, while cargo 1.100 lays build output out as
# target/<profile>/build/<pkg>/<hash>/{fingerprint,out,…} (one directory per unit). So this script
# understands both layouts:
#   new layout  target/<profile>/build/<pkg>/<hash>/  → per <pkg>, keep the KEEP newest hash dirs,
#               delete the others once they are older than MAX_AGE days.
#   old layout  target/<profile>/{deps,.fingerprint,build}/*  → delete entries older than MAX_AGE days.
#   both        target/<profile>/incremental/*  → delete sessions older than MAX_AGE days.
# Deleting a unit cargo still wanted is safe: its fingerprint/outputs go missing, so cargo rebuilds it.
#
# Safety (a manual prune in session 012 broke a build that was running):
#   - nothing is pruned while any cargo / rustc / clippy-driver process runs on the machine
#     (checked by exact process name, so this script's own command line never matches);
#   - each target dir is pruned under `flock -n <target>/.build.lock`: a build holding it → skipped.
#     Pass --lock-held when the caller already holds that lock (docs/scripts/capped.sh does).
#
# Usage: prune-targets.sh [--dry-run] [--lock-held] [--max-age-days N] [--keep N] [ROOT|TARGET_DIR…]
#   default root: ~/Projects. A ROOT is searched for Cargo target dirs (marked by CACHEDIR.TAG).
#   --install  copy this script to ~/.local/bin/prune-cargo-targets and install + enable a daily
#              systemd user timer (cargo-prune.timer) that runs it over ~/Projects.
set -euo pipefail

max_age=1      # days a superseded unit must be untouched before it goes
keep=2         # newest variants kept per unit (pkg + fingerprint name), whatever their age
dry=0
lock_held=0
roots=()

log() { printf 'prune-targets: %s\n' "$*" >&2; }

install_timer() {
  local bin="$HOME/.local/bin/prune-cargo-targets" unit="$HOME/.config/systemd/user"
  mkdir -p "$(dirname "$bin")" "$unit"
  install -m 0755 "$0" "$bin"
  cat >"$unit/cargo-prune.service" <<EOF
[Unit]
Description=Prune stale Cargo build output under ~/Projects (skips while cargo runs)

[Service]
Type=oneshot
Nice=19
IOSchedulingClass=idle
ExecStart=$bin $HOME/Projects
EOF
  cat >"$unit/cargo-prune.timer" <<'EOF'
[Unit]
Description=Daily prune of stale Cargo build output

[Timer]
OnCalendar=daily
RandomizedDelaySec=1h
Persistent=true

[Install]
WantedBy=timers.target
EOF
  systemctl --user daemon-reload
  systemctl --user enable --now cargo-prune.timer
  log "installed $bin and cargo-prune.timer"
  systemctl --user list-timers cargo-prune.timer --no-pager
}

while (($#)); do
  case "$1" in
    --dry-run) dry=1 ;;
    --lock-held) lock_held=1 ;;
    --max-age-days) max_age="$2"; shift ;;
    --keep) keep="$2"; shift ;;
    --install) install_timer; exit 0 ;;
    -h|--help) sed -n '2,30p' "$0"; exit 0 ;;
    *) roots+=("$1") ;;
  esac
  shift
done
((${#roots[@]})) || roots=("$HOME/Projects")

# Any build anywhere → do nothing this round (the timer retries tomorrow; capped.sh retries next build).
# With --lock-held the caller's own cargo has not started yet, and other builds use other target dirs.
if ((!lock_held)) && pgrep -x 'cargo|rustc|clippy-driver' >/dev/null; then
  log "a cargo/rustc process is running: skipping this round"
  exit 0
fi

freed=0
remove() { # remove PATH…: delete (or report) and count the bytes
  local p kb
  for p in "$@"; do
    kb=$(du -sk "$p" 2>/dev/null | cut -f1) || kb=0
    freed=$((freed + kb))
    if ((dry)); then log "would delete $p (${kb} KiB)"; else rm -rf -- "$p"; fi
  done
}

prune_profile() { # one target/<profile> dir
  local prof="$1" pkg
  # New layout: one hash dir per UNIT, and one package has many units (its lib, each integration
  # test binary, its build script…), so the grouping key is <pkg>/<unit>, the unit being the name
  # of the fingerprint/*.json file (e.g. "test-integration-test-playlists"). A unit's age is the
  # mtime of its fingerprint/ dir (cargo rewrites files there on every rebuild). Per key: keep the
  # $keep newest whatever their age; delete older variants past $max_age days. A unit that is
  # still used but untouched for weeks is the newest of its key, so it stays.
  if [[ -d "$prof/build" ]]; then
    mapfile -t stale < <(
      # The unit's name file: "lib-chorus_api" (cargo 1.100; older cargos wrote "<unit>.json").
      # Session 017: matching only *.json found nothing, and /home filled up three times in one night.
      find "$prof/build" -mindepth 4 -maxdepth 4 -path '*/fingerprint/*' -type f \
        -not -name 'dep-*' -not -name 'invoked.timestamp' -printf '%h %f\n' 2>/dev/null |
      while read -r fp unit; do
        unitdir="${fp%/fingerprint}"
        pkg="$(basename "$(dirname "$unitdir")")"
        printf '%s %s/%s %s\n' "$(stat -c %Y "$fp")" "$pkg" "${unit%.json}" "$unitdir"
      done | sort -k2,2 -k1,1nr |
      awk -v keep="$keep" -v cut="$(($(date +%s) - max_age * 86400))" '
        $2 != key { key = $2; n = 0 }
        { n++; if (n > keep && $1 < cut) print $3 }' | sort -u)
    ((${#stale[@]})) && remove "${stale[@]}"
    # Old-layout build-script dirs sitting in the same build/ directory.
    mapfile -t stale < <(find "$prof/build" -mindepth 1 -maxdepth 1 -type d -name '*-[0-9a-f]*' \
      -regextype egrep -regex '.*-[0-9a-f]{16}' -mtime +"$max_age")
    ((${#stale[@]})) && remove "${stale[@]}"
  fi
  local d
  for d in deps .fingerprint incremental; do
    [[ -d "$prof/$d" ]] || continue
    mapfile -t stale < <(find "$prof/$d" -mindepth 1 -maxdepth 1 -mtime +"$max_age")
    ((${#stale[@]})) && remove "${stale[@]}"
  done
  return 0
}

prune_target() { # one Cargo target dir
  local t="$1" prof
  for prof in "$t"/*/; do
    prof="${prof%/}"
    [[ -d "$prof/build" || -d "$prof/deps" || -d "$prof/incremental" ]] && prune_profile "$prof"
    # cross-compiled targets: target/<triple>/<profile>
    for sub in "$prof"/*/; do
      sub="${sub%/}"
      [[ -d "$sub/build" || -d "$sub/deps" ]] && prune_profile "$sub"
    done
  done
  return 0
}

for root in "${roots[@]}"; do
  # Cargo writes the tag only when it makes the directory itself; .rustc_info.json is always there.
  if [[ -f "$root/CACHEDIR.TAG" || -f "$root/.rustc_info.json" ]]; then targets=("$root")
  else mapfile -t targets < <(find "$root" -name CACHEDIR.TAG -path '*/target/CACHEDIR.TAG' \
         -not -path '*/node_modules/*' -printf '%h\n' 2>/dev/null)
  fi
  for t in "${targets[@]}"; do
    before=$freed
    if ((lock_held)); then
      prune_target "$t"
    else
      # Hold the target's build lock so a build starting now waits for us (and we skip a running one).
      # (Not a subshell: `freed` must survive.)
      exec 9>>"$t/.build.lock"
      if flock -n 9; then prune_target "$t"; else log "busy (build lock held): skipping $t"; fi
      exec 9>&-
    fi
    ((freed > before)) && log "$t: $(((freed - before) / 1024)) MiB"
  done
done
log "$( ((dry)) && echo 'would free' || echo freed) $((freed / 1024)) MiB in total"
