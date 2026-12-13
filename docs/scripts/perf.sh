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
# The `perf-release` profile (not `perf`: target/perf/ is the harness work dir): release optimisation, thin LTO, 16 codegen units (Cargo.toml says why).
# Set PERF_PROFILE=release to measure the deploy build itself.
profile="${PERF_PROFILE:-perf-release}"
printf '== perf.sh: building chorusd and chorus-perf (profile %s)\n' "$profile"
cargo build --profile "$profile" -p chorus-server -p chorus-perf
printf '== perf.sh: running the budgets\n'
./target/"$profile"/chorus-perf --chorusd "target/$profile/chorusd" "$@"
