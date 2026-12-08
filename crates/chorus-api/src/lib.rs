//! chorus-api: the native API adapter.
//!
//! JSON (zstd/br) REST + a WebSocket for change-log pushes and Chorus Connect, described with
//! OpenAPI so the TypeScript and Kotlin clients are generated, never hand-written. DTOs are
//! separate from domain types and DB rows. Built in milestone M1.
