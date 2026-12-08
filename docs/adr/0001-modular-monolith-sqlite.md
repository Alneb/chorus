# ADR 0001: a modular monolith on axum + sqlx + SQLite

- **Status:** accepted (2026-12-08, owner's choice in session c25864f3)
- **Context:** one owner (multi-user ready), a home server, existing projects (coldstore, tubekeep,
  fileparty) already proven on axum + SQLite. Heavy jobs (transcodes, analysis) must not stall playback.
- **Decision:** one binary and one SQLite file, built from a Cargo workspace of crates. Jobs run
  in-process with per-kind concurrency and priority. sqlx gives compile-time-checked queries, matching
  the "make bugs compile errors" rule. The crate boundaries allow splitting out a worker process later.
- **Rejected:** server + worker processes (coordination cost); microservices (glue for one user);
  rusqlite (queries checked only at runtime); SeaORM/Diesel (fight hand-written SQL).
- **Consequences:** the `.sqlx/` offline query cache is committed. Writes go through one writer task to
  avoid SQLITE_BUSY.
