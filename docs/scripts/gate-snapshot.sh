#!/usr/bin/env bash
# gate-snapshot.sh: run gate.sh on a snapshot of the working tree, so editing can go on while it
# runs (owner, session 008: "you wait too much on checks and build"). The snapshot is a detached
# git worktree under target/ (ignored), refreshed by rsync from the working tree each run, with
# its own cargo target dir (incremental between runs) and the main tree's web/node_modules.
#
#   bash docs/scripts/gate-snapshot.sh [rust|web|all]    # prints the gate's log; last line PASS or FAIL
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(git -C "$here" rev-parse --show-toplevel)"
snap="$root/target/gate-tree"
if [[ ! -d "$snap" ]]; then
  echo "== snapshot: creating the worktree at $snap"
  git -C "$root" worktree add --detach "$snap" HEAD >/dev/null
fi
echo "== snapshot: copying the working tree"
# By checksum, without copying mtimes: a file edited while the previous gate compiled has an mtime
# older than that build's fingerprint, and cargo would skip it (found 2026-12-10). A changed file
# gets a fresh mtime here; an unchanged one isn't touched, so builds stay incremental.
rsync -rlpD --checksum --no-times --delete --exclude=/.git --exclude=/.claude --exclude=/target --exclude=/web/node_modules "$root/" "$snap/"
[[ -e "$snap/web/node_modules" ]] || ln -s "$root/web/node_modules" "$snap/web/node_modules"
echo "== snapshot: gate at $(git -C "$root" rev-parse --short HEAD) + working-tree changes"
cd "$snap"
if CARGO_TARGET_DIR="$root/target/gate-target" bash "$snap/docs/scripts/gate.sh" "${1:-all}"; then
  echo "== snapshot gate: PASS"
else
  echo "== snapshot gate: FAIL"
fi
