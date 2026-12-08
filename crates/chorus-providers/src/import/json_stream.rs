//! Streaming over big JSON files: the items of a top-level array, the items of an array under
//! one key of a top-level object, and capped JSON lines, each handed over one at a time as raw
//! JSON text. serde_json's `Deserializer::from_reader` reads incrementally, and a
//! `DeserializeSeed` visitor sees each item as soon as it is parsed, so memory stays at one item
//! however long the file is.

use std::fmt;
use std::io::{BufRead, Read};

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;

use super::ImportError;

/// The first non-whitespace byte (after a UTF-8 BOM), without consuming it.
pub fn peek_first<R: BufRead>(r: &mut R) -> std::io::Result<Option<u8>> {
    let mut first = true;
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            return Ok(None);
        }
        if first && buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
            r.consume(3);
            first = false;
            continue;
        }
        first = false;
        if let Some(i) = buf.iter().position(|b| !b.is_ascii_whitespace()) {
            let b = buf[i];
            r.consume(i);
            return Ok(Some(b));
        }
        let n = buf.len();
        r.consume(n);
    }
}

struct Items<'f> {
    f: &'f mut dyn FnMut(&RawValue),
    count: u64,
}

impl<'de> Visitor<'de> for &mut Items<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON array")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(item) = seq.next_element::<Box<RawValue>>()? {
            self.count += 1;
            (self.f)(&item);
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for &mut Items<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_seq(self)
    }
}

/// Every item of a top-level array.
pub fn each_in_array<R: Read>(reader: R, f: &mut dyn FnMut(&RawValue)) -> Result<(), ImportError> {
    let mut items = Items { f, count: 0 };
    // serde_json reads byte by byte: buffer, or a file costs a syscall per byte.
    let mut de = serde_json::Deserializer::from_reader(std::io::BufReader::with_capacity(64 * 1024, reader));
    let res = (&mut items).deserialize(&mut de).and_then(|()| de.end());
    res.map_err(|e| ImportError::Json { row: items.count, message: e.to_string() })
}

struct UnderKey<'k, 'f> {
    key: &'k str,
    items: Items<'f>,
    found: bool,
}

impl<'de> Visitor<'de> for &mut UnderKey<'_, '_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a JSON object with an array under `{}`", self.key)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(k) = map.next_key::<String>()? {
            if k == self.key {
                self.found = true;
                map.next_value_seed(&mut self.items)?;
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(())
    }
}

/// Every item of the array under `key` in a top-level object; other keys are skipped unread.
/// `Ok(false)` if the object has no such key.
pub fn each_under_key<R: Read>(reader: R, key: &str, f: &mut dyn FnMut(&RawValue)) -> Result<bool, ImportError> {
    let mut v = UnderKey { key, items: Items { f, count: 0 }, found: false };
    // serde_json reads byte by byte: buffer, or a file costs a syscall per byte.
    let mut de = serde_json::Deserializer::from_reader(std::io::BufReader::with_capacity(64 * 1024, reader));
    let res = de.deserialize_map(&mut v).and_then(|()| de.end());
    res.map_err(|e| ImportError::Json { row: v.items.count, message: e.to_string() })?;
    Ok(v.found)
}

/// Longest JSON line read whole; a ListenBrainz listen is at most 10 KiB.
pub const MAX_LINE: usize = 1 << 20;

/// Every non-blank line. A line over [`MAX_LINE`] is passed as `None` (skipped as unreadable)
/// and read past without being held.
pub fn each_line<R: BufRead>(mut r: R, f: &mut dyn FnMut(Option<&str>)) -> Result<(), ImportError> {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let mut limited = (&mut r).take(u64::try_from(MAX_LINE).unwrap_or(u64::MAX) + 1);
        let n = limited.read_until(b'\n', &mut buf)?;
        if n == 0 {
            return Ok(());
        }
        if buf.len() > MAX_LINE && buf.last() != Some(&b'\n') {
            // Too long: drain the rest of the line.
            let mut sink = Vec::new();
            loop {
                sink.clear();
                let mut chunk = (&mut r).take(64 * 1024);
                let m = chunk.read_until(b'\n', &mut sink)?;
                if m == 0 || sink.last() == Some(&b'\n') {
                    break;
                }
            }
            f(None);
            continue;
        }
        match std::str::from_utf8(&buf) {
            Ok(s) if s.trim().is_empty() => {}
            Ok(s) => f(Some(s.trim())),
            Err(_) => f(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_items_arrive_one_by_one() {
        let mut seen = Vec::new();
        each_in_array(&b"[{\"a\":1}, 2, \"x\"]"[..], &mut |v| seen.push(v.get().to_owned())).unwrap();
        assert_eq!(seen, ["{\"a\":1}", "2", "\"x\""]);
        let err = each_in_array(&b"[1, 2, oops]"[..], &mut |_| {}).unwrap_err();
        assert!(matches!(err, ImportError::Json { row: 2, .. }), "{err}");
    }

    #[test]
    fn arrays_under_a_key_skip_the_rest() {
        let mut n = 0;
        let doc = br#"{"maloja": {"export_time": 1}, "scrobbles": [1, 2, 3], "z": [9]}"#;
        assert!(each_under_key(&doc[..], "scrobbles", &mut |_| n += 1).unwrap());
        assert_eq!(n, 3);
        assert!(!each_under_key(&b"{\"x\": []}"[..], "scrobbles", &mut |_| {}).unwrap());
    }

    #[test]
    fn lines_skip_blanks_and_cap_length() {
        let long = "x".repeat(MAX_LINE + 10);
        let input = format!("a\n\n  \n{long}\nb");
        let mut seen = Vec::new();
        each_line(input.as_bytes(), &mut |l| seen.push(l.map(str::to_owned))).unwrap();
        assert_eq!(seen, [Some("a".to_owned()), None, Some("b".to_owned())]);
    }

    #[test]
    fn peeking_skips_bom_and_whitespace() {
        let mut r = std::io::BufReader::new(&b"\xEF\xBB\xBF \n [1]"[..]);
        assert_eq!(peek_first(&mut r).unwrap(), Some(b'['));
        let mut rest = String::new();
        r.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "[1]");
    }
}
