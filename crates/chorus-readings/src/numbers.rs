//! Numbers and what they count change where they meet: いち and ほん are "ippon", さん and ほん "sanbon".

/// The two as they sound together, in katakana.
pub fn meet(number: &str, counted: &str) -> Option<(String, String)> {
    let first = counted.chars().next()?;
    let behind = &counted[first.len_utf8()..];
    let breathed = "ハヒフヘホ".contains(first);
    if (number, counted) == ("サン", "セン") {
        return Some((number.to_owned(), "ゼン".to_owned()));
    }
    // バ and パ stand one and two behind ハ, and so for the whole row.
    let harder = |by: u32| Some(format!("{}{behind}", char::from_u32(u32::from(first) + by)?));
    if breathed && matches!(number, "サン" | "ナン") {
        return Some((number.to_owned(), harder(if first == 'フ' { 2 } else { 1 })?));
    }
    if !shortens(number, first) {
        return None;
    }
    let last = number.chars().next_back()?;
    let short = format!("{}ッ", &number[..number.len() - last.len_utf8()]);
    Some((short, if breathed { harder(2)? } else { counted.to_owned() }))
}

/// Whether the number loses its last sound before what is counted: いち and こ are "ikko", ろく and さい "rokusai".
fn shortens(number: &str, first: char) -> bool {
    let hard = "カキクケコハヒフヘホ".contains(first);
    match number {
        "イチ" | "ハチ" | "ジュウ" => hard || "サシスセソタチツテト".contains(first),
        "ロク" | "ヒャク" => hard,
        _ => false,
    }
}
