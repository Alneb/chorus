# ADR 0001: a modular monolith on axum, sqlx and SQLite

- **Status:** accepted
- **Context:** chorus runs on a home server for a few users. It should be simple to install and back up, and heavy work such
  as transcoding must not interrupt playback.
- **Decision:** one server binary and one SQLite file, built from a Cargo workspace of crates with clear boundaries.
  Background work runs in the same process. sqlx checks the queries against the schema at compile time.
- **Alternatives:**
  - A server with worker processes, or microservices: coordination without a benefit at this size.
  - rusqlite: queries are checked only at run time.
  - SeaORM or Diesel: a poor fit for hand-written SQL.
- **Consequences:** there is one process to run and one file to back up. The query data in `.sqlx/` is committed. Writes go
  through a single writer ([ADR 0008](0008-single-writer-pool-and-offline-sqlx.md)). The crate boundaries allow a separate
  worker process later.
