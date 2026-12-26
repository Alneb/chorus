//! Kana in Latin letters: Hepburn, with long vowels as they are written (`ou`, `uu`).

/// Hiragana as katakana; anything else as it is.
pub fn katakana(text: &str) -> String {
    let one = |c: char| match c {
        '\u{3041}'..='\u{3096}' => char::from_u32(u32::from(c) + 0x60).unwrap_or(c),
        _ => c,
    };
    text.chars().map(one).collect()
}

/// Katakana in Latin letters; a space and a hyphen stay.
pub fn latin(kana: &str) -> String {
    let mut out = String::with_capacity(kana.len());
    let mut chars = kana.chars().peekable();
    let mut doubled = false;
    while let Some(c) = chars.next() {
        match c {
            'ッ' => {
                doubled = true;
                continue;
            }
            'ー' => out.extend(out.chars().last().filter(|v| "aiueo".contains(*v))),
            'ン' => {
                out.push('n');
                // きんえん is "kin'en", きねん "kinen".
                out.extend(chars.peek().filter(|n| "アイウエオヤユヨ".contains(**n)).map(|_| '\''));
            }
            ' ' | '-' => out.push(c),
            _ => {
                let both = chars.peek().and_then(|n| blended(c, *n));
                if both.is_some() {
                    chars.next();
                }
                let said = both.unwrap_or_else(|| single(c).to_owned());
                if doubled && !said.starts_with(['a', 'i', 'u', 'e', 'o', 'n']) {
                    out.extend(if said.starts_with("ch") { Some('t') } else { said.chars().next() });
                }
                out.push_str(&said);
            }
        }
        doubled = false;
    }
    out
}

/// A kana with the small one behind it.
fn blended(c: char, small: char) -> Option<String> {
    match small {
        'ャ' | 'ュ' | 'ョ' => with_y(c, single(small)),
        'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' => with_vowel(c, small),
        _ => None,
    }
}

/// `said` is "ya", "yu" or "yo".
fn with_y(c: char, said: &str) -> Option<String> {
    let own = single(c);
    if matches!(c, 'テ' | 'デ' | 'フ' | 'ヴ') {
        return Some(format!("{}{said}", &own[..1]));
    }
    let start = own.strip_suffix('i').filter(|s| !s.is_empty())?;
    let said = if matches!(start, "sh" | "ch" | "j") { &said[1..] } else { said };
    Some(format!("{start}{said}"))
}

fn with_vowel(c: char, small: char) -> Option<String> {
    let (own, vowel) = (single(c), single(small));
    // The same vowel again only makes it longer: ねぇ, ふぅ.
    if own.ends_with(vowel) {
        return None;
    }
    let start = match (c, small) {
        ('フ' | 'ヴ' | 'ツ', _) => own.strip_suffix('u')?,
        ('シ' | 'ジ' | 'チ', _) => own.strip_suffix('i')?,
        ('テ' | 'デ', 'ィ') | ('ト' | 'ド', 'ゥ') => &own[..1],
        ('ウ', _) => "w",
        ('ク', _) => "kw",
        ('グ', _) => "gw",
        ('イ', 'ェ') => "y",
        _ => return None,
    };
    Some(format!("{start}{vowel}"))
}

fn single(c: char) -> &'static str {
    const ROWS: [(&str, [&str; 5]); 15] = [
        ("アイウエオ", ["a", "i", "u", "e", "o"]),
        ("カキクケコ", ["ka", "ki", "ku", "ke", "ko"]),
        ("ガギグゲゴ", ["ga", "gi", "gu", "ge", "go"]),
        ("サシスセソ", ["sa", "shi", "su", "se", "so"]),
        ("ザジズゼゾ", ["za", "ji", "zu", "ze", "zo"]),
        ("タチツテト", ["ta", "chi", "tsu", "te", "to"]),
        ("ダヂヅデド", ["da", "ji", "zu", "de", "do"]),
        ("ナニヌネノ", ["na", "ni", "nu", "ne", "no"]),
        ("ハヒフヘホ", ["ha", "hi", "fu", "he", "ho"]),
        ("バビブベボ", ["ba", "bi", "bu", "be", "bo"]),
        ("パピプペポ", ["pa", "pi", "pu", "pe", "po"]),
        ("マミムメモ", ["ma", "mi", "mu", "me", "mo"]),
        ("ラリルレロ", ["ra", "ri", "ru", "re", "ro"]),
        ("ァィゥェォ", ["a", "i", "u", "e", "o"]),
        ("ヤヰユヱヨ", ["ya", "i", "yu", "e", "yo"]),
    ];
    let row = ROWS.iter().find_map(|(kana, said)| Some(said[kana.chars().position(|k| k == c)?]));
    row.unwrap_or(match c {
        'ワ' | 'ヮ' => "wa",
        'ヲ' => "o",
        'ヴ' => "vu",
        'ヵ' => "ka",
        'ヶ' => "ga",
        'ャ' => "ya",
        'ュ' => "yu",
        'ョ' => "yo",
        _ => "",
    })
}
