//! chorus-jobs: the durable, typed job queue.
//!
//! A `JobKind` enum (Scan, Identify, Acquire, Transcode, Analyze, Import, SyncSink, …), per-kind
//! concurrency and priority, durable across restarts, cancellable, progress published as events.
//! Every stage logs a named step with an explanation. Built in milestone M1.
