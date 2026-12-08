# ADR 0008: one-connection write pool, compile-time-checked queries with offline data

- **Status:** accepted (M1, session 001, 2026-12-08)
- **Context:** PLAN §3.5 asks for "one writer task" over SQLite WAL and compile-time-checked sqlx queries.
  Tests and normal builds should not need a running database.
- **Decision:**
  1. **The writer is a sqlx pool with `max_connections = 1`**, and every write transaction begins with `BEGIN IMMEDIATE`. Reads use a separate read-only pool.
     The pool is the queue: writes are serialised without a hand-written channel/actor, and no write can hit `SQLITE_BUSY` from another chorus writer.
  2. **All writes go through `WriteTx`.** It records `Change`s and appends them to the change log in the same transaction on commit.
  3. **Queries use `sqlx::query!`** against the offline data committed in `.sqlx/`. `.cargo/config.toml` sets `SQLX_OFFLINE=true`.
     `docs/scripts/sqlx-prepare.sh` regenerates the data from the migrations, and the gate checks it (`--check`).
- **Consequences:**
  - A query that doesn't match the schema fails to compile.
  - Changing a query needs one extra command, and forgetting it fails the gate.
  - If cross-caller write batching becomes necessary (scrobble bursts, M2), a task can be put in front of the pool without changing `WriteTx`'s API.
- **Rejected:**
  - **rusqlite with a dedicated thread:** simpler for a single writer, but it is not the owner's chosen sqlx stack, and we would lose the compile-time query checks.
  - **Runtime-checked queries only:** a typo in SQL would surface as a test failure at best.

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
