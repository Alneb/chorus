//! How the data files made outside chorus are opened.

use std::path::Path;
use std::time::Duration;

use sqlx::ConnectOptions as _;
use sqlx::sqlite::SqliteConnectOptions;

/// Only to be read. That it is slow after a start, read from the disk place by place, is no fault to warn of.
pub fn options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .busy_timeout(Duration::from_secs(5))
        .log_slow_statements(log::LevelFilter::Info, Duration::from_secs(1))
}
