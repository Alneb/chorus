#!/usr/bin/env bash
# perf.sh: build the release binaries and check PLAN §3.5's budgets against a synthetic library.
#
#   bash docs/scripts/perf.sh                 # 100k tracks (the budget size)
#   bash docs/scripts/perf.sh --tracks 5000   # a quick shakedown
#
# The synthetic database is cached in target/perf/ (first 100k build: about a minute). Exit status
# is non-zero when a budget is missed. Results and history: docs/design/PERF.md.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(git -C "$here" rev-parse --show-toplevel)"
cd "$root"
printf '== perf.sh: building chorusd and chorus-perf (release)\n'
cargo build --release -p chorus-server -p chorus-perf
printf '== perf.sh: running the budgets\n'
./target/release/chorus-perf "$@"
