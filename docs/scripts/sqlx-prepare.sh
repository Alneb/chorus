#!/usr/bin/env bash
# Regenerate sqlx's offline query data (.sqlx/) after changing a query or a migration.
#
# Why: chorus-store's queries are checked against the real schema at compile time
# (`sqlx::query!`). Normal builds read the cached results in `.sqlx/` (SQLX_OFFLINE=true is set in
# .cargo/config.toml), so they need no database. This script builds a throwaway database from the
# migrations, points sqlx at it and rewrites `.sqlx/`. Commit the result with the query change.
#
# `--check` only verifies that `.sqlx/` is current (used by the gate).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
DB="$ROOT/target/sqlx-dev.db"
mkdir -p "$ROOT/target"
rm -f "$DB" "$DB-wal" "$DB-shm"
export DATABASE_URL="sqlite://$DB"
export SQLX_OFFLINE=false
echo "== sqlx: building $DB from crates/chorus-store/migrations"
cargo sqlx database create
cargo sqlx migrate run --source crates/chorus-store/migrations
echo "== sqlx: preparing offline query data ${1:-}"
cargo sqlx prepare --workspace ${1:-} -- --all-targets --keep-going
echo "== sqlx: done"
