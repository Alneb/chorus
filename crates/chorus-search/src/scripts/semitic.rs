//! Arabic and Hebrew. Most vowels aren't written, so this is a hint for who knows the word; what the letters for
//! w/u and y/i stand for is told by their neighbours.

use any_ascii::any_ascii_char;

fn table(c: char) -> String {
    any_ascii_char(c).chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

pub fn arabic(word: &[char]) -> String {
    let long_a = |c: Option<&char>| c.is_some_and(|c| "اآأة".contains(*c));
    let one = |(at, c): (usize, &char)| {
        // A consonant where it starts the word or stands beside a long "a".
        let consonant = at == 0 || long_a(word.get(at + 1)) || long_a(word.get(at - 1));
        match c {
            'و' => if consonant { "w" } else { "u" }.to_owned(),
            'ي' | 'ی' => if consonant { "y" } else { "i" }.to_owned(),
            'ا' | 'آ' | 'أ' | 'ع' | 'ة' | 'ى' => "a".to_owned(),
            'إ' | 'ئ' => "i".to_owned(),
            'ؤ' => "u".to_owned(),
            'ث' => "th".to_owned(),
            'ذ' => "dh".to_owned(),
            _ => table(*c),
        }
    };
    word.iter().enumerate().map(one).collect()
}

pub fn hebrew(word: &[char]) -> String {
    let one = |(at, c): (usize, &char)| match c {
        'ו' if at > 0 => "o".to_owned(),
        'י' if at > 0 => "i".to_owned(),
        'ב' if at == 0 => "b".to_owned(),
        'כ' if at == 0 => "k".to_owned(),
        'פ' if at == 0 => "p".to_owned(),
        'ש' => "sh".to_owned(),
        'ח' => "ch".to_owned(),
        'א' | 'ע' => "a".to_owned(),
        _ => table(*c),
    };
    word.iter().enumerate().map(one).collect()
}
