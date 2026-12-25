//! Words typed a little wrong: how far a typed word is from the beginning of a real one.

/// Mistakes that are looked past in a word of so many letters. In a short word one other letter is another word.
pub(crate) const fn allowed(letters: usize) -> usize {
    match letters {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// The fewest mistakes with which `typed` begins `word`: a letter too many, one missing, another one, or two
/// neighbours swapped each count one. `None` when there are more than `most`.
pub(crate) fn mistakes(typed: &[char], word: &str, most: usize) -> Option<usize> {
    let word: Vec<char> = word.chars().take(typed.len() + most).collect();
    if word.len() + most < typed.len() {
        return None;
    }
    // One row for each typed letter: how far the letters typed so far are from the word's first 0, 1, 2 … letters.
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=word.len()).collect();
    for (i, t) in typed.iter().enumerate() {
        let mut row = Vec::with_capacity(last.len());
        row.push(i + 1);
        for (j, w) in word.iter().enumerate() {
            let mut far = (last[j] + usize::from(t != w)).min(last[j + 1] + 1).min(row[j] + 1);
            if i > 0 && j > 0 && *t == word[j - 1] && typed[i - 1] == *w {
                far = far.min(before[j - 1] + 1);
            }
            row.push(far);
        }
        if row.iter().all(|far| *far > most) {
            return None;
        }
        before = std::mem::replace(&mut last, row);
    }
    last.into_iter().min().filter(|far| *far <= most)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn far(typed: &str, word: &str) -> Option<usize> {
        let typed: Vec<char> = typed.chars().collect();
        mistakes(&typed, word, allowed(typed.len()))
    }

    #[test]
    fn a_letter_missing_too_many_other_or_swapped_is_one_mistake() {
        assert_eq!(far("metalica", "metallica"), Some(1));
        assert_eq!(far("nirvanna", "nirvana"), Some(1));
        assert_eq!(far("beatels", "beatles"), Some(1), "swapped");
        assert_eq!(far("radiohaed", "radiohead"), Some(1));
        assert_eq!(far("depeshe", "depeche"), Some(1));
        assert_eq!(far("extremoduro", "extremoduro"), Some(0));
        assert_eq!(far("extermodura", "extremoduro"), Some(2));
    }

    #[test]
    fn a_word_not_typed_to_its_end_may_have_one_too() {
        assert_eq!(far("metalic", "metallica"), Some(1));
        assert_eq!(far("schizoyd", "schizoidman"), Some(1));
    }

    #[test]
    fn short_words_and_other_words_stay_what_they_are() {
        assert_eq!(far("abc", "abd"), None);
        assert_eq!(far("halo", "hello"), None);
        assert_eq!(far("queen", "green"), None);
        assert_eq!(far("metallica", "met"), None, "the word is much shorter than what was typed");
    }
}
