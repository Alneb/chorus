//! The `subsonic-response` envelope, in JSON or XML.
//!
//! Payloads are plain `Serialize` structs (camelCase). The JSON form is the envelope as an object.
//! The XML form follows Subsonic's convention, derived generically from the same JSON value, so a
//! payload is written once:
//! * an object becomes an element; its scalar fields become attributes;
//! * an object or array field becomes child elements named after the field (an array repeats the
//!   element once per item);
//! * a field named `value` becomes the element's text (lyrics).
//!
//! Errors use Subsonic's codes and still answer HTTP 200, as the spec requires (clients read
//! `status="failed"`, not the HTTP status).

use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Map, Value, json};

/// The Subsonic API version chorus speaks.
pub const API_VERSION: &str = "1.16.1";

/// Requested encoding (`f=json|xml`; XML is the protocol's default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Xml,
    Json,
}

impl Format {
    pub fn from_param(f: Option<&str>) -> Self {
        match f {
            Some("json") => Self::Json,
            _ => Self::Xml,
        }
    }
}

/// Subsonic error codes chorus uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    Generic = 0,
    MissingParameter = 10,
    WrongCredentials = 40,
    /// OpenSubsonic: the given authentication mechanism is not supported.
    AuthNotSupported = 42,
    /// OpenSubsonic: more than one authentication mechanism was given.
    ConflictingAuth = 43,
    /// OpenSubsonic: invalid API key.
    InvalidApiKey = 44,
    /// The credentials are valid but the device lacks the scope this method needs.
    NotAuthorized = 50,
    NotFound = 70,
}

/// A Subsonic error: a code and a message that says how to fix it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubsonicError {
    pub code: ErrorCode,
    pub message: String,
}

impl SubsonicError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
    pub fn missing(param: &str) -> Self {
        Self::new(ErrorCode::MissingParameter, format!("required parameter `{param}` is missing"))
    }
    pub fn not_found(what: &str) -> Self {
        Self::new(ErrorCode::NotFound, format!("{what} not found"))
    }
}

/// Wrap a payload (`key` is the element name, e.g. `album`) in the envelope.
pub fn ok(format: Format, key: Option<&str>, payload: Option<Value>) -> Response {
    let mut body = base("ok");
    if let (Some(k), Some(v)) = (key, payload) {
        body.insert(k.to_owned(), v);
    }
    render(format, body)
}

/// Serialise a payload for [`ok`]. Our payload types are plain structs, so this cannot fail; if
/// it ever did, the client gets a generic error rather than a panic.
pub fn to_value<T: Serialize>(payload: &T) -> Result<Value, SubsonicError> {
    serde_json::to_value(payload).map_err(|e| SubsonicError::new(ErrorCode::Generic, format!("encoding failed: {e}")))
}

pub fn error(format: Format, err: &SubsonicError) -> Response {
    let mut body = base("failed");
    body.insert("error".into(), json!({ "code": err.code as u8, "message": err.message }));
    render(format, body)
}

fn base(status: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("status".into(), Value::from(status));
    m.insert("version".into(), Value::from(API_VERSION));
    m.insert("type".into(), Value::from("chorus"));
    m.insert("serverVersion".into(), Value::from(env!("CARGO_PKG_VERSION")));
    m.insert("openSubsonic".into(), Value::from(true));
    m
}

fn render(format: Format, body: Map<String, Value>) -> Response {
    match format {
        Format::Json => {
            let v = json!({ "subsonic-response": Value::Object(body) });
            ([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], v.to_string()).into_response()
        }
        Format::Xml => {
            let mut out = String::from(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
            write_element(&mut out, "subsonic-response", &body, Some(r#"xmlns="http://subsonic.org/restapi""#));
            ([(header::CONTENT_TYPE, HeaderValue::from_static("text/xml; charset=utf-8"))], out).into_response()
        }
    }
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Characters XML 1.0 forbids (control codes in messy tags) are dropped, not escaped.
            '\u{FFFE}' | '\u{FFFF}' => {}
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

fn write_element(out: &mut String, name: &str, obj: &Map<String, Value>, extra_attr: Option<&str>) {
    out.push('<');
    out.push_str(name);
    if let Some(a) = extra_attr {
        out.push(' ');
        out.push_str(a);
    }
    let mut text = None;
    for (k, v) in obj {
        if k == "value" {
            text = scalar(v);
        } else if let Some(s) = scalar(v) {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            escape(&s, out);
            out.push('"');
        }
    }
    out.push('>');
    if let Some(t) = text {
        escape(&t, out);
    }
    for (k, v) in obj {
        match v {
            Value::Object(child) => write_element(out, k, child, None),
            Value::Array(items) => {
                for item in items {
                    match item {
                        Value::Object(child) => write_element(out, k, child, None),
                        other => {
                            // An array of scalars (e.g. `genres`) becomes repeated text elements.
                            if let Some(s) = scalar(other) {
                                out.push('<');
                                out.push_str(k);
                                out.push('>');
                                escape(&s, out);
                                out.push_str("</");
                                out.push_str(k);
                                out.push('>');
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml_of(key: &str, v: &Value) -> String {
        let mut body = Map::new();
        body.insert(key.into(), v.clone());
        let mut out = String::new();
        write_element(&mut out, "r", &body, None);
        out
    }

    #[test]
    fn objects_become_attributes_and_children() {
        let v = json!({ "id": "al-1", "name": "Rock & Roll <3", "song": [{ "id": "tr-1" }, { "id": "tr-2" }] });
        assert_eq!(
            xml_of("album", &v),
            r#"<r><album id="al-1" name="Rock &amp; Roll &lt;3"><song id="tr-1"></song><song id="tr-2"></song></album></r>"#
        );
    }

    #[test]
    fn control_characters_are_dropped() {
        let v = json!({ "name": "bad\u{1}tag" });
        assert_eq!(xml_of("x", &v), r#"<r><x name="badtag"></x></r>"#);
    }

    #[test]
    fn format_defaults_to_xml() {
        assert_eq!(Format::from_param(None), Format::Xml);
        assert_eq!(Format::from_param(Some("json")), Format::Json);
        assert_eq!(Format::from_param(Some("jsonp")), Format::Xml);
    }
}
