//! Google Takeout's history as a web page, which it writes unless JSON is asked for: each row of it, in the words of
//! the JSON file ([`super::youtube_music`]).
//!
//! `<div class="outer-cell …"><div …><div class="header-cell …"><p …>YouTube Music<br></p></div><div class="content-cell …">
//! Watched <a href="https://music.youtube.com/watch?v=…">Song</a><br><a href="…">Artist - Topic</a><br>26 Dec 2026,
//! 14:55:12 CET<br></div>…`
//!
//! The time is written as the account's language does, in the zone it names. A month nobody here knows, a zone, or a date
//! in numbers that can be read two ways is not guessed: that row has no time.

use std::io::BufRead;

use chrono::{FixedOffset, NaiveDate, TimeZone};
use serde_json::{Value, json};

const CELL: &str = "<div class=\"outer-cell";
/// No row is near this long; what is, is no row.
const MOST: usize = 1 << 20;

/// Every row of the page.
pub fn each_row<R: BufRead>(mut r: R, each: &mut dyn FnMut(Value)) -> std::io::Result<()> {
    let (mut cell, mut tag) = (Vec::new(), Vec::new());
    loop {
        tag.clear();
        let more = std::io::Read::take(&mut r, MOST as u64).read_until(b'>', &mut tag)? > 0;
        let begins = tag.windows(CELL.len()).any(|w| w == CELL.as_bytes());
        if begins || !more {
            if let Some(row) = row(&String::from_utf8_lossy(&cell)) {
                each(row);
            }
            cell.clear();
        }
        if !more {
            return Ok(());
        }
        if cell.len() < MOST {
            cell.extend_from_slice(&tag);
        }
    }
}

fn row(cell: &str) -> Option<Value> {
    let (head, rest) = cell.split_once("content-cell")?;
    let said = rest.split_once('>')?.1.split("</div>").next()?;
    let mut lines = said.split("<br>");
    let watched = lines.next()?;
    let lines: Vec<String> = lines.map(words).filter(|l| !l.is_empty()).collect();
    let (when, who) = lines.split_last()?;
    let url = watched.split_once("href=\"").and_then(|(_, u)| u.split('"').next()).map(words);
    let header = head.split_once("<p").and_then(|(_, p)| p.split_once('>')).and_then(|(_, p)| p.split('<').next());
    let names: Vec<Value> = who.first().map(|name| json!({"name": name})).into_iter().collect();
    Some(json!({
        "header": header.map(words),
        "title": words(watched),
        "titleUrl": url,
        "subtitles": names,
        "time": time(when).unwrap_or_else(|| when.clone()),
    }))
}

/// The text of a piece of the page.
fn words(html: &str) -> String {
    let mut text = String::new();
    let mut pieces = html.split('<');
    text.push_str(pieces.next().unwrap_or_default());
    for piece in pieces {
        text.push_str(piece.split_once('>').map_or("", |(_, after)| after));
    }
    let mut plain = String::new();
    let mut rest = text.as_str();
    while let Some((before, after)) = rest.split_once('&') {
        plain.push_str(before);
        let sign =
            after.split_once(';').filter(|(name, _)| name.len() <= 8).and_then(|(name, r)| Some((sign(name)?, r)));
        if let Some((sign, after)) = sign {
            plain.push(sign);
            rest = after;
        } else {
            plain.push('&');
            rest = after;
        }
    }
    plain.push_str(rest);
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sign(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" | "emsp" => ' ',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    })
}

/// "26 Dec 2026, 14:55:12 CET", "Dec 26, 2026, 2:55:12 PM CET", "26.12.2026, 14:55:12 MEZ" as RFC 3339.
fn time(said: &str) -> Option<String> {
    let parts: Vec<&str> = said.split([' ', ',']).filter(|p| !p.is_empty()).collect();
    let clock =
        parts.iter().position(|p| p.matches(':').count() == 2 && p.starts_with(|c: char| c.is_ascii_digit()))?;
    let (date, after) = (&parts[..clock], &parts[clock + 1..]);
    let mut hms = parts[clock].split(':').map(|n| n.parse::<u32>().ok());
    let (mut hour, minute, second) = (hms.next()??, hms.next()??, hms.next()??);
    let (half, zone) = match after {
        // "2:55:12 p. m. GMT-5", as in Latin America.
        [half, m, zone] => (Some(format!("{half}{m}").to_lowercase().replace('.', "")), zone),
        [half, zone] => (Some(half.to_lowercase().replace('.', "")), zone),
        [zone] => (None, zone),
        _ => return None,
    };
    match half.as_deref() {
        Some("am") if hour == 12 => hour = 0,
        Some("pm") if hour < 12 => hour += 12,
        Some("am" | "pm") | None => {}
        Some(_) => return None,
    }
    let at = day_of(date)?.and_hms_opt(hour, minute, second)?;
    Some(zone_named(zone)?.from_local_datetime(&at).single()?.to_rfc3339())
}

/// The date in these words, its month by its name or between dots.
fn day_of(words: &[&str]) -> Option<NaiveDate> {
    let (mut day, mut month, mut year) = (None, None, None);
    for part in words {
        if let [d, m, y] = part.split('.').collect::<Vec<_>>()[..]
            && let (Ok(d), Ok(m), Ok(y)) = (d.parse(), m.parse(), y.parse())
        {
            (day, month, year) = (Some(d), Some(m), Some(y));
        } else if let Ok(n) = part.trim_end_matches('.').parse::<u32>() {
            if n > 31 { year = i32::try_from(n).ok() } else { day = Some(n) }
        } else {
            month = month.or_else(|| month_named(part));
        }
    }
    NaiveDate::from_ymd_opt(year?, month?, day?)
}

/// In English, Spanish, French, German, Italian, Portuguese and Dutch, whole or cut short.
fn month_named(word: &str) -> Option<u32> {
    let plain = |c: char| match c {
        'é' | 'è' => 'e',
        'û' => 'u',
        'ä' => 'a',
        'ç' => 'c',
        c => c,
    };
    let word: String = word.to_lowercase().chars().map(plain).collect();
    let months: [&[&str]; 12] = [
        &["jan", "ene", "gen"],
        &["feb", "fev"],
        &["mar", "mrz", "maa", "mrt"],
        &["apr", "abr", "avr"],
        &["may", "mai", "mag", "mei"],
        &["jun", "juin", "giu"],
        &["jul", "juil", "lug"],
        &["aug", "ago", "aou"],
        &["sep", "set"],
        &["oct", "okt", "ott", "out"],
        &["nov"],
        &["dec", "dez", "dic"],
    ];
    let at = months.iter().position(|names| names.iter().any(|n| word.starts_with(n)))?;
    u32::try_from(at + 1).ok()
}

/// Names that stand for one zone only; "IST" is India's, Ireland's and Israel's.
fn zone_named(zone: &str) -> Option<FixedOffset> {
    let minutes = match zone {
        "UTC" | "GMT" | "WET" | "Z" => 0,
        "CET" | "MEZ" | "BST" | "WEST" => 60,
        "CEST" | "MESZ" | "EET" => 120,
        "EEST" | "MSK" => 180,
        "JST" | "KST" => 540,
        "EDT" => -240,
        "EST" | "CDT" => -300,
        "CST" | "MDT" => -360,
        "MST" | "PDT" => -420,
        "PST" => -480,
        _ => {
            let by = zone.strip_prefix("GMT").or_else(|| zone.strip_prefix("UTC"))?.replace('−', "-");
            let (sign, by) = by.strip_prefix('-').map_or_else(|| (1, by.strip_prefix('+')), |by| (-1, Some(by)));
            let (hours, minutes) = by?.split_once(':').unwrap_or((by?, "0"));
            sign * (hours.parse::<i32>().ok()? * 60 + minutes.parse::<i32>().ok()?)
        }
    };
    FixedOffset::east_opt(minutes.checked_mul(60)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_as_they_are_written_and_never_guessed() {
        let same = "2026-12-26T14:55:12+01:00";
        for said in [
            "26 Dec 2026, 14:55:12 CET",
            "Dec 26, 2026, 2:55:12\u{202f}PM CET",
            "26 dic 2026, 14:55:12 CET",
            "26 déc. 2026, 14:55:12 CET",
            "26 de dez. de 2026, 14:55:12 GMT+1",
            "26.12.2026, 14:55:12 MEZ",
        ] {
            assert_eq!(time(&words(said)).as_deref(), Some(same), "{said}");
        }
        assert_eq!(time("30 Sept 2026, 0:05:00 GMT-3:30").as_deref(), Some("2026-09-30T00:05:00-03:30"));
        assert_eq!(time("Jun 1, 2026, 12:00:00 AM UTC").as_deref(), Some("2026-06-01T00:00:00+00:00"));
        assert_eq!(time("26 dic 2026, 2:55:12 p. m. GMT-5").as_deref(), Some("2026-12-26T14:55:12-05:00"));
        for said in ["6/7/2026, 14:55:12 CET", "26 Dec 2026, 14:55:12 IST", "26 Dec 2026", "yesterday", ""] {
            assert_eq!(time(said), None, "{said}");
        }
    }

    #[test]
    fn text_is_freed_of_the_page_around_it() {
        assert_eq!(
            words("Watched <a href=\"x\">Rock &amp; Roll&#39;s &quot;End&quot;</a>"),
            "Watched Rock & Roll's \"End\""
        );
        assert_eq!(words("AT&T & more; &unknown;"), "AT&T & more; &unknown;");
    }
}
