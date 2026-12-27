//! A tracing layer that copies chorusd's warnings and errors into the Server page's log
//! (`chorus_api::status::LogRing`), so the admin can read them without a shell on the server.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::time::Duration;

use chorus_api::status::LogRing;
use chorus_domain::time::UnixMs;
use chorus_services::background::Job;
use chorus_services::reports::Told;
use chorus_store::Store;
use chorus_wire::status::{LogLevel, LogLine};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

/// The process's log, shared by the layer (installed first thing in `main`) and the API's ports.
pub static LOG: std::sync::LazyLock<LogRing> = std::sync::LazyLock::new(LogRing::default);

/// The layer; give the same [`LogRing`] to `Ports::with_log`.
#[derive(Debug)]
pub struct Copy(pub LogRing);

impl<S: Subscriber> Layer<S> for Copy {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let level = match *event.metadata().level() {
            Level::ERROR => LogLevel::Error,
            Level::WARN => LogLevel::Warn,
            _ => return,
        };
        let mut fields = Fields::default();
        event.record(&mut fields);
        self.0.push(LogLine {
            at: chorus_services::scrobble::now(),
            level,
            target: event.metadata().target().to_owned(),
            message: fields.message,
            fields: fields.rest.trim_start().to_owned(),
        });
    }
}

/// The event's message, and its other fields as `key=value`.
#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            value.clone_into(&mut self.message);
        } else {
            let _ = write!(self.rest, " {}={value}", field.name());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            let _ = write!(self.rest, " {}={value:?}", field.name());
        }
    }
}

/// Errors are looked for so often.
const LOOKED: Duration = Duration::from_secs(120);

/// A crash of one task goes to the log like any error, so that it is reported too.
pub fn log_panics() {
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(ToString::to_string).unwrap_or_default();
        let said = info.payload();
        let why = said.downcast_ref::<&str>().copied().or_else(|| said.downcast_ref::<String>().map(String::as_str));
        tracing::error!(at, "crashed: {}", why.unwrap_or("no reason given"));
    }));
}

/// The server reports its own errors [as the apps do theirs](chorus_services::reports).
pub fn reporting(store: Store, log: LogRing) -> Job {
    Job::new("own errors", LOOKED, move || {
        let (store, log) = (store.clone(), log.clone());
        async move {
            report(&store, &log).await?;
            Ok(false)
        }
    })
}

/// Each error since the last report, once however often it came.
async fn report(store: &Store, log: &LogRing) -> anyhow::Result<()> {
    let reports = chorus_services::Services::new(store).reports();
    let since = reports.server_reported().await?.unwrap_or(UnixMs(0));
    let lines = log.lines();
    let mut told = BTreeSet::new();
    for line in lines.iter().filter(|l| l.level == LogLevel::Error && l.at > since) {
        if !told.insert((&line.target, &line.message)) {
            continue;
        }
        let what = format!("{} ({})", line.message, line.target);
        let app = concat!("Server ", env!("CARGO_PKG_VERSION"));
        let one = Told { by_person: false, app, what: &what, detail: &line.fields, server: "" };
        reports.add(None, one).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_error_is_reported_once_and_a_warning_never() {
        let (store, _dir) = chorus_store::testutil::store().await;
        let log = LogRing::default();
        let line = |level, message: &str| LogLine {
            at: chorus_services::scrobble::now(),
            level,
            target: "t".into(),
            message: message.into(),
            fields: String::new(),
        };
        for l in [line(LogLevel::Error, "crashed"), line(LogLevel::Error, "crashed"), line(LogLevel::Warn, "slow")] {
            log.push(l);
        }
        report(&store, &log).await.unwrap();
        report(&store, &log).await.unwrap();
        let all = chorus_services::Services::new(&store).reports().reports().await.unwrap();
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!((all[0].what.as_str(), all[0].times), ("crashed (t)", 1));
    }
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn warnings_and_errors_are_kept_with_their_fields_and_info_is_not() {
        let ring = LogRing::default();
        let subscriber = tracing_subscriber::registry().with(Copy(ring.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("not kept");
            tracing::warn!(path = "/music/x", "the catalogue can't be opened");
            tracing::error!(code = 3, "it broke");
        });
        let json = serde_json::to_value(ring.lines()).unwrap();
        let lines = json.as_array().unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0]["message"], "it broke");
        assert_eq!(lines[0]["fields"], "code=3");
        assert_eq!(lines[1]["level"], "warn");
        assert_eq!(lines[1]["fields"], "path=/music/x");
    }
}
