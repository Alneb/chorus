//! A tracing layer that copies chorusd's warnings and errors into the Server page's log
//! (`chorus_api::status::LogRing`), so the admin can read them without a shell on the server.

use std::fmt::Write as _;

use chorus_api::status::LogRing;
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

#[cfg(test)]
mod tests {
    use super::*;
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
