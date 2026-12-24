//! CUE sheets [G-060]: which songs one long audio file holds, and where each begins.
//!
//! Only what divides a file is read: the commands `FILE`, `TRACK`, `INDEX 01`, `TITLE`, `PERFORMER`, `SONGWRITER`,
//! `ISRC`, and the date, genre and disc number that rippers put into `REM`. Everything else is passed over. A sheet that
//! contradicts itself is refused whole ([`CueError`]): half a division would lose songs.

use std::borrow::Cow;

use thiserror::Error;

use crate::time::DurationMs;

/// Frames in a second of a CD, the unit sheets count in.
const FRAMES: u64 = 75;

/// Why a sheet can't be used.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CueError {
    #[error("line {0}: {1}")]
    Line(usize, &'static str),
    #[error("track {0} has no beginning (INDEX 01)")]
    NoStart(u32),
    #[error("track {0} begins no later than the one before it")]
    OutOfOrder(u32),
    #[error("track {0} begins after the file's end")]
    PastTheEnd(u32),
    #[error("it names no track")]
    Empty,
}

/// A sheet as written. No text in it is blank.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    /// The album's title and artist.
    pub title: Option<String>,
    pub performer: Option<String>,
    pub date: Option<String>,
    pub genre: Option<String>,
    pub disc: Option<u32>,
    pub files: Vec<SheetFile>,
}

/// One `FILE` of a sheet, and the tracks that begin in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetFile {
    /// As written, often with a path of the computer it was ripped on.
    pub name: String,
    pub tracks: Vec<SheetTrack>,
}

/// One `TRACK`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetTrack {
    pub number: u32,
    /// Not a CD's data track, which holds no sound.
    pub audio: bool,
    pub title: Option<String>,
    pub performer: Option<String>,
    pub songwriter: Option<String>,
    pub isrc: Option<String>,
    pub start: DurationMs,
}

/// A song in a longer file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CuePart<'a> {
    pub track: &'a SheetTrack,
    pub start: DurationMs,
    /// `None`: to the file's end.
    pub end: Option<DurationMs>,
    /// `None`: how long the file is isn't known.
    pub duration: Option<DurationMs>,
}

impl SheetFile {
    /// Whether this one file holds several songs. A sheet with a file for each track divides nothing.
    pub fn is_divided(&self) -> bool {
        self.tracks.iter().filter(|t| t.audio).count() > 1
    }

    /// The songs of the file, which is `length` long: each to the beginning of the next track.
    ///
    /// # Errors
    /// A track that begins past the file's end: the sheet is of another file.
    pub fn parts(&self, length: Option<DurationMs>) -> Result<Vec<CuePart<'_>>, CueError> {
        let ends = self.tracks.iter().skip(1).map(|t| Some(t.start)).chain([None]);
        let mut parts = Vec::with_capacity(self.tracks.len());
        for (track, end) in self.tracks.iter().zip(ends) {
            if length.is_some_and(|l| track.start >= l) {
                return Err(CueError::PastTheEnd(track.number));
            }
            if track.audio {
                let duration = end.or(length).map(|e| DurationMs(e.0.saturating_sub(track.start.0)));
                parts.push(CuePart { track, start: track.start, end, duration });
            }
        }
        Ok(parts)
    }

    /// Which of the audio files `beside` a sheet this one is, by its place among them. The sheet called `sheet` may name
    /// it in other letter case, or by the `.wav` it was before somebody made a FLAC of it; and a sheet that names only
    /// one file is of the audio file with its own name. `None`: none of them, or it can't be told which.
    pub fn found_among(&self, beside: &[&str], sheet: &str, only: bool) -> Option<usize> {
        let named = self.name.rsplit(['/', '\\']).next().unwrap_or_default();
        let one = |same: &dyn Fn(&str) -> bool| {
            let mut all = beside.iter().enumerate().filter(|(_, n)| same(n)).map(|(i, _)| i);
            all.next().filter(|_| all.next().is_none())
        };
        one(&|n| n == named)
            .or_else(|| one(&|n| lower(n) == lower(named)))
            .or_else(|| one(&|n| lower(stem(n)) == lower(stem(named))))
            .or_else(|| one(&|n| lower(stem(n)) == lower(stem(sheet))).filter(|_| only))
    }
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

fn lower(name: &str) -> String {
    name.to_lowercase()
}

/// A sheet's text: UTF-8, with or without its mark, else the Windows-1252 that most rippers wrote.
pub fn decode(bytes: &[u8]) -> Cow<'_, str> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|b| windows_1252(*b)).collect(), Cow::Borrowed)
}

/// Windows-1252 is Latin-1 but for these 32 places; the five it leaves empty are read as the control characters there.
fn windows_1252(byte: u8) -> char {
    const FROM_80: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9f => FROM_80[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// A place in a file, in CD frames, to the nearest millisecond.
const fn millis(frames: u64) -> DurationMs {
    DurationMs((frames * 80 + 3) / 6)
}

/// A place in a file as exactly as it was meant, in microseconds: milliseconds that came from a sheet stand for a CD
/// frame, and cutting at the frame leaves no gap and no click between two songs.
pub const fn exact_micros(at: DurationMs) -> u64 {
    let frames = (at.0 * FRAMES + 500) / 1000;
    if millis(frames).0 == at.0 { (frames * 80_000 + 3) / 6 } else { at.0 * 1000 }
}

/// Text in quotes, or bare to the end of the line.
fn value(rest: &str) -> Option<String> {
    let rest = rest.trim();
    let inner = match rest.strip_prefix('"') {
        Some(r) => r.rfind('"').map_or(r, |end| &r[..end]),
        None => rest,
    };
    Some(inner.trim()).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// The name in `"name" WAVE`; the kind of file isn't needed.
fn file_name(rest: &str) -> Option<String> {
    let rest = rest.trim();
    if rest.starts_with('"') {
        return value(rest);
    }
    value(rest.rsplit_once(char::is_whitespace).map_or(rest, |(name, _)| name))
}

/// `mm:ss:ff`.
fn place(s: &str) -> Option<DurationMs> {
    let mut parts = s.split(':').map(|p| p.parse::<u64>().ok());
    let (minutes, seconds, frames) = (parts.next()??, parts.next()??, parts.next()??);
    let fine = parts.next().is_none() && minutes < 10_000 && seconds < 60 && frames < FRAMES;
    fine.then(|| millis((minutes * 60 + seconds) * FRAMES + frames))
}

/// The first word of a line, and the rest.
fn word(line: &str) -> (&str, &str) {
    let line = line.trim();
    line.split_once(char::is_whitespace).map_or((line, ""), |(w, rest)| (w, rest.trim_start()))
}

/// A sheet while it is read.
#[derive(Default)]
struct Reading {
    sheet: Sheet,
    /// The track that is being described.
    open: Option<SheetTrack>,
    /// The file it begins in, once its `INDEX 01` said so: some rippers put the `FILE` of a track after its `TRACK`.
    begins_in: Option<usize>,
}

impl Reading {
    /// The open track is complete.
    fn close(&mut self) -> Result<(), CueError> {
        let Some(track) = self.open.take() else { return Ok(()) };
        let file = self.begins_in.take().ok_or(CueError::NoStart(track.number))?;
        let tracks = &mut self.sheet.files[file].tracks;
        if tracks.last().is_some_and(|before| before.start >= track.start) {
            return Err(CueError::OutOfOrder(track.number));
        }
        tracks.push(track);
        Ok(())
    }

    fn line(&mut self, command: &str, rest: &str) -> Result<(), &'static str> {
        match command {
            "TITLE" => match &mut self.open {
                Some(t) => t.title = value(rest),
                None => self.sheet.title = value(rest),
            },
            "PERFORMER" => match &mut self.open {
                Some(t) => t.performer = value(rest),
                None => self.sheet.performer = value(rest),
            },
            "SONGWRITER" => {
                if let Some(t) = &mut self.open {
                    t.songwriter = value(rest);
                }
            }
            "ISRC" => {
                if let Some(t) = &mut self.open {
                    t.isrc = value(rest);
                }
            }
            "FILE" => {
                let name = file_name(rest).ok_or("a FILE without a name")?;
                self.sheet.files.push(SheetFile { name, tracks: Vec::new() });
            }
            "INDEX" => self.index(rest)?,
            "REM" => self.remark(rest),
            _ => {}
        }
        Ok(())
    }

    fn index(&mut self, rest: &str) -> Result<(), &'static str> {
        let (number, at) = word(rest);
        let at = place(at.trim()).ok_or("a time that isn't mm:ss:ff")?;
        // 00 is the pause before the track, 02 and on are places within it.
        if number.parse() == Ok(1_u32) {
            let track = self.open.as_mut().ok_or("an INDEX before any TRACK")?;
            track.start = at;
            self.begins_in = Some(self.sheet.files.len().checked_sub(1).ok_or("an INDEX before any FILE")?);
        }
        Ok(())
    }

    fn remark(&mut self, rest: &str) {
        let (what, rest) = word(rest);
        let sheet = &mut self.sheet;
        match what.to_ascii_uppercase().as_str() {
            "DATE" => sheet.date = value(rest),
            "GENRE" => sheet.genre = value(rest),
            "DISCNUMBER" => sheet.disc = value(rest).and_then(|n| n.parse().ok()).filter(|n| *n > 0),
            _ => {}
        }
    }
}

/// Read a sheet's text ([`decode`]).
///
/// # Errors
/// It names no track, or contradicts itself.
pub fn parse(text: &str) -> Result<Sheet, CueError> {
    let mut reading = Reading::default();
    for (n, line) in text.lines().enumerate() {
        let (command, rest) = word(line);
        let command = command.to_ascii_uppercase();
        if command == "TRACK" {
            reading.close()?;
            let (number, kind) = word(rest);
            let number = number.parse().map_err(|_| CueError::Line(n + 1, "a TRACK without a number"))?;
            let audio = kind.trim().eq_ignore_ascii_case("AUDIO");
            reading.open = Some(SheetTrack { number, audio, ..SheetTrack::default() });
            continue;
        }
        reading.line(&command, rest).map_err(|why| CueError::Line(n + 1, why))?;
    }
    reading.close()?;
    if reading.sheet.files.iter().all(|f| f.tracks.is_empty()) {
        return Err(CueError::Empty);
    }
    Ok(reading.sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALBUM: &str = r#"REM GENRE "Trip Hop"
REM DATE 1998
REM COMMENT "ExactAudioCopy v1.0"
REM DISCNUMBER 2
PERFORMER "Massive Attack"
TITLE "Mezzanine"
FILE "D:\Rips\Mezzanine.wav" WAVE
  TRACK 01 AUDIO
    TITLE "Angel"
    PERFORMER "Massive Attack feat. Horace Andy"
    SONGWRITER "Horace Andy"
    ISRC GBAAA9800123
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Risingson"
    INDEX 00 06:16:10
    INDEX 01 06:18:01
    INDEX 02 07:00:00
"#;

    #[test]
    fn a_rippers_sheet_is_read() {
        let s = parse(ALBUM).unwrap();
        assert_eq!((s.title.as_deref(), s.performer.as_deref()), (Some("Mezzanine"), Some("Massive Attack")));
        assert_eq!((s.date.as_deref(), s.genre.as_deref(), s.disc), (Some("1998"), Some("Trip Hop"), Some(2)));
        let [file] = s.files.as_slice() else { panic!("{:?}", s.files) };
        assert!(file.is_divided());
        let first = &file.tracks[0];
        assert_eq!((first.number, first.title.as_deref()), (1, Some("Angel")));
        assert_eq!(first.performer.as_deref(), Some("Massive Attack feat. Horace Andy"));
        assert_eq!((first.songwriter.as_deref(), first.isrc.as_deref()), (Some("Horace Andy"), Some("GBAAA9800123")));

        let parts = file.parts(Some(DurationMs(700_000))).unwrap();
        // 1/75 of a second is 13.3 ms.
        let second = DurationMs(378_013);
        assert_eq!((parts[0].start, parts[0].end, parts[0].duration), (DurationMs(0), Some(second), Some(second)));
        assert_eq!((parts[1].start, parts[1].end), (second, None));
        assert_eq!(parts[1].duration, Some(DurationMs(321_987)), "to the file's end");
        assert_eq!(file.parts(None).unwrap()[1].duration, None);
        assert_eq!(file.parts(Some(DurationMs(300_000))), Err(CueError::PastTheEnd(2)));
    }

    #[test]
    fn text_is_utf8_or_windows_1252() {
        assert_eq!(decode("TITLE \"Début\"".as_bytes()), "TITLE \"Début\"");
        assert_eq!(decode(b"\xef\xbb\xbfTITLE x"), "TITLE x", "without its mark");
        assert_eq!(decode(b"TITLE \"D\xe9but \x96 It\x92s \x80\""), "TITLE \"Début – It’s €\"");
    }

    #[test]
    fn quotes_and_missing_fields() {
        let text = "FILE album.flac WAVE\nTRACK 1 AUDIO\n TITLE Say \"Yes\"\n INDEX 01 0:0:0\n\
                    TRACK 2 AUDIO\n TITLE \"The \"Best\" Of\"\n PERFORMER \"\"\n INDEX 01 1:0:0\n";
        let s = parse(text).unwrap();
        assert_eq!((&s.title, &s.performer, &s.date), (&None, &None, &None));
        assert_eq!(s.files[0].name, "album.flac");
        let titles: Vec<_> = s.files[0].tracks.iter().map(|t| t.title.as_deref()).collect();
        assert_eq!(titles, [Some("Say \"Yes\""), Some("The \"Best\" Of")]);
        assert_eq!(s.files[0].tracks[1].performer, None, "blank is none");
        let spaced = parse("FILE my album.flac WAVE\nTRACK 1 AUDIO\nINDEX 01 0:0:0").unwrap();
        assert_eq!(spaced.files[0].name, "my album.flac");
        assert!(!spaced.files[0].is_divided(), "one track is the whole file");
    }

    #[test]
    fn a_file_for_each_track_divides_nothing() {
        let each = "FILE \"1.flac\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nFILE \"2.flac\" WAVE\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n";
        assert!(parse(each).unwrap().files.iter().all(|f| !f.is_divided()));
        // The pause of the next song at the end of each file: the TRACK comes before its FILE.
        let gaps = "FILE \"1.flac\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 00 03:00:00\nFILE \"2.flac\" WAVE\nINDEX 01 00:00:00\n";
        let s = parse(gaps).unwrap();
        assert_eq!(s.files.iter().map(|f| f.tracks.len()).collect::<Vec<_>>(), [1, 1]);
    }

    #[test]
    fn a_data_track_ends_the_song_before_it() {
        let text = "FILE a.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 01:00:00\nTRACK 03 MODE1/2352\nINDEX 01 02:00:00\n";
        let s = parse(text).unwrap();
        let parts = s.files[0].parts(Some(DurationMs(200_000))).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1].end, Some(DurationMs(120_000)));
    }

    #[test]
    fn a_broken_sheet_is_refused_whole() {
        let sheet = |body: &str| parse(&format!("FILE a.flac WAVE\n{body}"));
        assert_eq!(parse("just some notes"), Err(CueError::Empty));
        assert_eq!(sheet("TRACK 01 AUDIO\nTITLE x\n"), Err(CueError::NoStart(1)));
        assert_eq!(sheet("TRACK one AUDIO\n"), Err(CueError::Line(2, "a TRACK without a number")));
        for time in ["00:60:00", "00:00:75", "00:00", "0:0:0:0", "x"] {
            let e = sheet(&format!("TRACK 01 AUDIO\nINDEX 01 {time}\n"));
            assert_eq!(e, Err(CueError::Line(3, "a time that isn't mm:ss:ff")), "{time}");
        }
        let back = "TRACK 01 AUDIO\nINDEX 01 02:00:00\nTRACK 02 AUDIO\nINDEX 01 01:00:00\n";
        assert_eq!(sheet(back), Err(CueError::OutOfOrder(2)));
        let homeless = "TRACK 01 AUDIO\nINDEX 01 00:00:00\n";
        assert_eq!(parse(homeless), Err(CueError::Line(2, "an INDEX before any FILE")));
    }

    #[test]
    fn a_sheet_finds_its_file() {
        let file = |name: &str| SheetFile { name: name.into(), tracks: Vec::new() };
        let here = ["Album.flac", "Bonus.flac", "Live.flac", "live.mp3"];
        let of = |name: &str, only| file(name).found_among(&here, "Album.cue", only);
        assert_eq!(of("Bonus.flac", false), Some(1));
        assert_eq!(of("C:\\rips\\bonus.FLAC", false), Some(1), "letter case and folders don't count");
        assert_eq!(of("bonus.wav", false), Some(1), "made a FLAC since");
        assert_eq!(of("live.wav", false), None, "which of two?");
        assert_eq!(of("CDImage.wav", true), Some(0), "the sheet's own name");
        assert_eq!(of("CDImage.wav", false), None);
    }

    /// A CD's frame is 588 samples, so microseconds find the very sample again.
    #[test]
    fn places_are_exact_to_the_sample() {
        for frames in [0, 1, 2, 3, 28_351, 337_499] {
            let micros = exact_micros(millis(frames));
            assert_eq!((micros * 441 + 5_000) / 10_000, frames * 588, "{frames}");
        }
        assert_eq!(exact_micros(DurationMs(5)), 5_000, "no frame begins there");
    }
}
