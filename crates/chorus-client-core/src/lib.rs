//! chorus-client-core: everything a client does that is not drawing screens.
//!
//! Generated API client, sync engine (change-log cursor), local SQLite mirror, offline manager
//! (pins + smart cache within a byte budget), queue model, the **player actor** (the single owner
//! of queue and playback state; the fix for tuna's two-queues bug), PlayEvent/Listen outbox,
//! Connect client, CD reader. Used directly by the TUI and Tauri, through UniFFI by Android.
//! Built in milestone M3.
