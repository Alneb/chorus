//! Streaming over big JSON files: the items of a top-level array, the items of an array under
//! a key path of a top-level object, and capped JSON lines, each handed over one at a time as
//! raw JSON text. Memory stays at one item however long the file is, and an item is held only up
//! to [`MAX_ITEM`] (a line up to [`MAX_LINE`]): anything bigger is read past and reported.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;

use serde_json::value::RawValue;

use super::{ImportError, SkipReason};

/// A file opened for reading, and whether it is a zip archive.
pub fn open(path: &Path) -> std::io::Result<(BufReader<File>, bool)> {
    let mut r = BufReader::new(File::open(path)?);
    let zipped = r.fill_buf()?.starts_with(b"PK\x03\x04");
    Ok((r, zipped))
}

/// Hand over every file of a zip archive whose name is `wanted`, in the archive's order.
pub fn each_zipped<R: Read + Seek>(
    r: R,
    wanted: impl Fn(&Path) -> bool,
    each: &mut dyn FnMut(&str, &mut dyn BufRead) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    let archive = |e: zip::result::ZipError| ImportError::Archive(e.to_string());
    let mut zip = zip::ZipArchive::new(r).map_err(archive)?;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(archive)?;
        // A name that is not valid text is not one of an export's files.
        let Ok(name) = entry.name().map(std::borrow::Cow::into_owned) else { continue };
        if entry.is_file() && wanted(Path::new(&name)) {
            each(&name, &mut BufReader::new(entry))?;
        }
    }
    Ok(())
}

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

/// Largest single item read whole: an array element, a Last.fm page, a one-object file's
/// `track` entry. A ListenBrainz listen is at most 10 KiB, a Spotify or Maloja row about 1 KiB,
/// a Last.fm page of 200 extended tracks about 0.5 MiB. Bigger items are read past, never held,
/// and reported as [`TooLarge`] (a skip), so one giant object can't exhaust memory.
pub const MAX_ITEM: usize = 4 << 20;
/// Longest object key compared (longer keys are never the ones looked for).
const MAX_KEY: usize = 256;

/// An item over the cap: how many bytes it had. It was read past, not parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLarge {
    pub bytes: u64,
}

impl TooLarge {
    /// The report entry for it.
    pub(crate) fn skip(self) -> (SkipReason, String) {
        (SkipReason::TooLarge, format!("an item of {} bytes (the limit is {MAX_ITEM})", self.bytes))
    }
}

/// One item: its JSON text, or the fact it was too large.
pub type Item<'a> = Result<&'a str, TooLarge>;

enum ScanError {
    Io(std::io::Error),
    Syntax(String),
}

impl From<std::io::Error> for ScanError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

fn syntax(m: impl Into<String>) -> ScanError {
    ScanError::Syntax(m.into())
}

/// A structural JSON scanner: finds where values start and end (strings, escapes, nesting)
/// without building them, so a value can be kept (up to a cap) or skipped in constant memory.
/// Kept items are then validated by serde_json; skipped values are only checked for balance.
/// Why not serde's `Deserializer::from_reader`: its `RawValue` buffers a whole item before the
/// caller can see its size.
struct Scanner<R> {
    r: BufReader<R>,
    /// Items handed over so far (for error messages).
    count: u64,
    buf: Vec<u8>,
}

impl<R: Read> Scanner<R> {
    fn new(reader: R) -> Self {
        Self { r: BufReader::with_capacity(64 * 1024, reader), count: 0, buf: Vec::new() }
    }

    /// The next non-whitespace byte, not consumed.
    fn peek(&mut self) -> std::io::Result<Option<u8>> {
        loop {
            let buf = self.r.fill_buf()?;
            if buf.is_empty() {
                return Ok(None);
            }
            if let Some(i) = buf.iter().position(|b| !b.is_ascii_whitespace()) {
                let b = buf[i];
                self.r.consume(i);
                return Ok(Some(b));
            }
            let n = buf.len();
            self.r.consume(n);
        }
    }

    fn expect(&mut self, want: u8, what: &str) -> Result<(), ScanError> {
        if self.peek()? == Some(want) {
            self.r.consume(1);
            Ok(())
        } else {
            Err(syntax(format!("expected {what}")))
        }
    }

    /// Read the value starting at the next non-whitespace byte into `self.buf`, keeping at most
    /// `cap + 1` bytes; returns its full length.
    fn value(&mut self, cap: usize) -> Result<u64, ScanError> {
        self.buf.clear();
        let first = self.peek()?.ok_or_else(|| syntax("unexpected end of the file"))?;
        let scalar = !matches!(first, b'{' | b'[' | b'"');
        let (mut depth, mut in_str, mut esc) = (0u32, false, false);
        let mut total: u64 = 0;
        loop {
            let chunk = self.r.fill_buf()?;
            if chunk.is_empty() {
                return if scalar && total > 0 { Ok(total) } else { Err(syntax("unexpected end of the file")) };
            }
            let mut end = None;
            for (i, &b) in chunk.iter().enumerate() {
                if scalar {
                    if matches!(b, b',' | b']' | b'}' | b':') || b.is_ascii_whitespace() {
                        end = Some(i);
                        break;
                    }
                } else if in_str {
                    if esc {
                        esc = false;
                    } else if b == b'\\' {
                        esc = true;
                    } else if b == b'"' {
                        in_str = false;
                        if depth == 0 {
                            end = Some(i + 1);
                            break;
                        }
                    }
                } else {
                    match b {
                        b'"' => in_str = true,
                        b'{' | b'[' => depth += 1,
                        b'}' | b']' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(i + 1);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            let n = end.unwrap_or(chunk.len());
            let room = (cap + 1).saturating_sub(self.buf.len());
            self.buf.extend_from_slice(&chunk[..n.min(room)]);
            total += n as u64;
            self.r.consume(n);
            if end.is_some() {
                return if total == 0 { Err(syntax("expected a value")) } else { Ok(total) };
            }
        }
    }

    /// The next value as one item: kept and validated, or reported too large.
    fn item(&mut self, f: &mut dyn FnMut(Item<'_>)) -> Result<(), ScanError> {
        let total = self.value(MAX_ITEM)?;
        self.count += 1;
        if total > MAX_ITEM as u64 {
            f(Err(TooLarge { bytes: total }));
        } else {
            let raw: &RawValue = serde_json::from_slice(&self.buf).map_err(|e| syntax(e.to_string()))?;
            f(Ok(raw.get()));
        }
        Ok(())
    }

    /// The items of the array that starts next.
    fn items(&mut self, f: &mut dyn FnMut(Item<'_>)) -> Result<(), ScanError> {
        self.expect(b'[', "a JSON array")?;
        if self.peek()? == Some(b']') {
            self.r.consume(1);
            return Ok(());
        }
        loop {
            self.item(f)?;
            match self.peek()? {
                Some(b',') => self.r.consume(1),
                Some(b']') => {
                    self.r.consume(1);
                    return Ok(());
                }
                _ => return Err(syntax("expected `,` or `]` after an item")),
            }
        }
    }

    /// Walk the object that starts next; at a key path in `targets`, hand over the items of its
    /// array (or the value itself, if it isn't one; `null` counts as absent). Objects on the way
    /// to a target are entered; everything else is skipped unread. Whether a target was found.
    fn object(
        &mut self,
        path: &mut Vec<String>,
        targets: &[&[&str]],
        f: &mut dyn FnMut(Item<'_>),
    ) -> Result<bool, ScanError> {
        let mut found = false;
        self.expect(b'{', "a JSON object")?;
        if self.peek()? == Some(b'}') {
            self.r.consume(1);
            return Ok(false);
        }
        loop {
            if self.peek()? != Some(b'"') {
                return Err(syntax("expected an object key"));
            }
            let len = self.value(MAX_KEY)?;
            let key = if len > MAX_KEY as u64 {
                String::new()
            } else {
                serde_json::from_slice::<String>(&self.buf).map_err(|e| syntax(e.to_string()))?
            };
            self.expect(b':', "`:` after a key")?;
            path.push(key);
            let same = |p: &&[&str]| p.len() == path.len() && p.iter().zip(path.iter()).all(|(a, b)| a == b);
            let target = targets.iter().any(same);
            let on_the_way =
                targets.iter().any(|p| p.len() > path.len() && p.iter().zip(path.iter()).all(|(a, b)| a == b));
            match self.peek()? {
                Some(b'[') if target => {
                    found = true;
                    self.items(f)?;
                }
                Some(b'n') if target => {
                    self.value(0)?;
                }
                Some(_) if target => {
                    found = true;
                    self.item(f)?;
                }
                Some(b'{') if on_the_way => found |= self.object(path, targets, f)?,
                _ => {
                    self.value(0)?;
                }
            }
            path.pop();
            match self.peek()? {
                Some(b',') => self.r.consume(1),
                Some(b'}') => {
                    self.r.consume(1);
                    return Ok(found);
                }
                _ => return Err(syntax("expected `,` or `}` after a value")),
            }
        }
    }

    /// Nothing but whitespace may follow the top-level value.
    fn end(&mut self) -> Result<(), ScanError> {
        if self.peek()?.is_some() { Err(syntax("trailing characters after the JSON value")) } else { Ok(()) }
    }

    fn error(&self, e: ScanError) -> ImportError {
        match e {
            ScanError::Io(e) => ImportError::Io(e),
            ScanError::Syntax(message) => ImportError::Json { row: self.count, message },
        }
    }
}

/// Every item of a top-level array (each at most [`MAX_ITEM`]).
pub fn each_in_array<R: Read>(reader: R, f: &mut dyn FnMut(Item<'_>)) -> Result<(), ImportError> {
    let mut s = Scanner::new(reader);
    let res = s.items(f).and_then(|()| s.end());
    res.map_err(|e| s.error(e))
}

/// Every item of the array under `key` in a top-level object; other keys are skipped unread.
/// `Ok(false)` if the object has no such key.
pub fn each_under_key<R: Read>(reader: R, key: &str, f: &mut dyn FnMut(Item<'_>)) -> Result<bool, ImportError> {
    each_under_paths(reader, &[&[key]], f)
}

/// Every item of the array at any of these key paths in a top-level object (a non-array value
/// there is one item). `Ok(false)` if none is present.
pub fn each_under_paths<R: Read>(
    reader: R,
    targets: &[&[&str]],
    f: &mut dyn FnMut(Item<'_>),
) -> Result<bool, ImportError> {
    let mut s = Scanner::new(reader);
    let res = s.object(&mut Vec::new(), targets, f).and_then(|found| s.end().map(|()| found));
    res.map_err(|e| s.error(e))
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
        let doc = br#"[{"a":1}, 2, "x", "a ] \" { [", [[], {"b": "}"}], null, -1.5e3 ]"#;
        each_in_array(&doc[..], &mut |v| seen.push(v.unwrap().to_owned())).unwrap();
        assert_eq!(seen, [r#"{"a":1}"#, "2", r#""x""#, r#""a ] \" { [""#, r#"[[], {"b": "}"}]"#, "null", "-1.5e3"]);
        let err = each_in_array(&b"[1, 2, oops]"[..], &mut |_| {}).unwrap_err();
        assert!(matches!(err, ImportError::Json { row: 3, .. }), "{err}");
        for broken in [&b"[1, 2"[..], b"[1,]", b"[1 2]", b"[1] x", b"{}", b"[{\"a\": [}]", b"[\"open"] {
            assert!(each_in_array(broken, &mut |_| {}).is_err(), "{}", String::from_utf8_lossy(broken));
        }
        each_in_array(&b"  [ ]  "[..], &mut |_| panic!("no items")).unwrap();
    }

    /// An item over the cap is reported with its size and read past, and the items after it
    /// still arrive. The input is generated lazily, so the big item is never in memory here either.
    #[test]
    fn oversized_items_are_skipped_not_held() {
        let big = MAX_ITEM + 10;
        let head = &b"[{\"a\": 1}, {\"pad\": \""[..];
        let tail = &b"\"}, {\"b\": 2}]"[..];
        let filler = std::io::repeat(b'x').take(big as u64);
        let reader = head.chain(filler).chain(tail);
        let mut seen = Vec::new();
        each_in_array(reader, &mut |v| seen.push(v.map(str::to_owned))).unwrap();
        assert_eq!(seen[0].as_deref(), Ok(r#"{"a": 1}"#));
        assert_eq!(seen[1], Err(TooLarge { bytes: (big + 11) as u64 }));
        assert_eq!(seen[2].as_deref(), Ok(r#"{"b": 2}"#));
    }

    #[test]
    fn items_up_to_the_cap_are_kept() {
        let item = format!("\"{}\"", "y".repeat(MAX_ITEM - 2));
        let doc = format!("[{item}]");
        let mut n = 0;
        each_in_array(doc.as_bytes(), &mut |v| {
            assert_eq!(v.unwrap().len(), MAX_ITEM);
            n += 1;
        })
        .unwrap();
        assert_eq!(n, 1);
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
    fn key_paths_enter_objects_and_take_single_values() {
        let doc = br#"{"recenttracks": {"@attr": {"page": "1"}, "track": [1, {"x": 2}]}, "other": {"track": [9]}}"#;
        let mut seen = Vec::new();
        let found = each_under_paths(&doc[..], &[&["recenttracks", "track"], &["track"]], &mut |v| {
            seen.push(v.unwrap().to_owned());
        })
        .unwrap();
        assert!(found);
        assert_eq!(seen, ["1", r#"{"x": 2}"#], "`other.track` is not a target path");
        let mut seen = Vec::new();
        assert!(
            each_under_paths(&br#"{"track": {"one": 1}}"#[..], &[&["track"]], &mut |v| seen
                .push(v.unwrap().to_owned()))
            .unwrap()
        );
        assert_eq!(seen, [r#"{"one": 1}"#]);
        assert!(
            !each_under_paths(&br#"{"track": null}"#[..], &[&["track"]], &mut |_| panic!("null is absent")).unwrap()
        );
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
