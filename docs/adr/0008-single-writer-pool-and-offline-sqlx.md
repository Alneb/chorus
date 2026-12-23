# ADR 0008: a write pool with one connection, and queries checked at compile time

- **Status:** accepted
- **Context:** SQLite allows one writer at a time. Queries should be checked against the schema, but a normal build should not
  need a database.
- **Decision:**
  1. The writer is a sqlx pool with one connection, and every write transaction starts with `BEGIN IMMEDIATE`. The pool acts
     as the queue. Reads use a separate read-only pool.
  2. All writes go through `WriteTx`, which appends the recorded `Change`s to the change log in the same transaction.
  3. Queries use `sqlx::query!` with the data committed in `.sqlx/`. `.cargo/config.toml` sets `SQLX_OFFLINE=true`,
     `docs/scripts/sqlx-prepare.sh` renews the data, and the gate checks it.
- **Alternatives:**
  - rusqlite on a dedicated thread: simple, but without checked queries.
  - Queries checked only at run time: a mistake would appear in a test at best.
- **Consequences:** chorus's own writes cannot block each other with `SQLITE_BUSY`. A query that does not fit the schema does
  not compile. Changing a query takes one more command, and the gate fails when it is forgotten.
