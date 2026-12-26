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
    let row = match first {
        'カ'..='コ' if !"ガギグゲゴ".contains(first) => 'カ',
        'サ' | 'シ' | 'ス' | 'セ' | 'ソ' => 'サ',
        'タ' | 'チ' | 'ツ' | 'テ' | 'ト' => 'タ',
        _ if breathed => 'ハ',
        _ => return None,
    };
    let shortens = match number {
        "イチ" | "ハチ" | "ジュウ" => true,
        "ロク" | "ヒャク" => matches!(row, 'カ' | 'ハ'),
        _ => false,
    };
    if !shortens {
        return None;
    }
    let last = number.chars().next_back()?;
    let short = format!("{}ッ", &number[..number.len() - last.len_utf8()]);
    Some((short, if breathed { harder(2)? } else { counted.to_owned() }))
}
