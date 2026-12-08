//! chorus-store: the SQLite store.
//!
//! Owns: sqlx repositories, migrations (STRICT tables), the `change` log appended in the same
//! transaction as every write (docs/ARCHITECTURE.md §Sync), and the **single writer task**: all
//! writes go through one channel and are batched into transactions, reads use a pool (WAL mode).
//! Nothing outside this crate writes SQL. Built in milestone M1.
