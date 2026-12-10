//! Small text helpers shared by the catalogue and the screens.

use chorus_wire::catalog::CreditPartDto;

/// A display credit as printed ("Burial feat. Four Tet").
pub fn credit(parts: &[CreditPartDto]) -> String {
    parts.iter().flat_map(|p| [p.credited_as.as_str(), p.join.as_str()]).collect()
}

/// `m:ss`, or `h:mm:ss` past an hour.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Lower-case key for sorting names ("the" is kept: the server's sort name decides that).
pub fn sort_key(s: &str) -> String {
    s.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(83_999), "1:23");
        assert_eq!(clock(3_723_000), "1:02:03");
    }
}
