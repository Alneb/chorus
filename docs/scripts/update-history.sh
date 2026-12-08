#!/usr/bin/env bash
# update-history.sh — regenerate docs/HISTORY.md from the git log.
#
# Run after every commit so the human-readable history stays in sync:
#   bash docs/scripts/update-history.sh
#
# Resolves the repo root from its OWN location, so it works from anywhere.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(git -C "$here" rev-parse --show-toplevel)"
out="$root/docs/HISTORY.md"
mkdir -p "$(dirname "$out")"

{
  echo "# History"
  echo
  echo "Generated from the git log by \`docs/scripts/update-history.sh\`."
  echo "Last regenerated: $(date '+%Y-%m-%d %H:%M:%S %Z')"
  echo
  echo "## Summary"
  echo
  echo "- Commits: $(git -C "$root" rev-list --count HEAD)"
  echo "- Branch: $(git -C "$root" rev-parse --abbrev-ref HEAD)"
  echo "- First commit: $(git -C "$root" log --reverse --format='%ad' --date=short | head -1)"
  echo "- Latest commit: $(git -C "$root" log -1 --format='%ad' --date=short)"
  echo
  echo "## Graph"
  echo
  echo '```'
  git -C "$root" log --graph --date=short \
      --pretty=format:'%h %ad %an %d %s' --all
  echo
  echo '```'
  echo
  echo "## Commits with stats"
  echo
  git -C "$root" log --date=short \
      --pretty=format:'### %h — %s%n%n- Author: %an%n- Date: %ad%n' --stat
  echo
  echo "## Working tree status at generation time"
  echo
  echo '```'
  git -C "$root" status --short --branch
  echo '```'
} > "$out"

echo "wrote $out"
