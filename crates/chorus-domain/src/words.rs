//! The words people put beside a song's title, by what they say of it and by language: "en vivo",
//! "dal vivo" and "ライブ" are one thing. [`crate::title`] reads a title's decorations with them and
//! [`crate::upload`] an upload's text, so a language is added here and nowhere else.
//!
//! They only class what already stands apart from the title (a bracket, a suffix). Whether a word
//! belongs to the name is told by the song itself where it is known ([`crate::upload::read`]).

use std::collections::BTreeSet;

use crate::listen::normalise;
use crate::matching::fold;
use crate::title::RecordingVersion as Is;

/// What a group of words says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Says {
    /// Which recording of the song it is.
    Version(Is),
    Remaster,
    /// Another edition of the same album.
    Edition,
    /// About the upload and not the song: video, lyrics, picture quality.
    Upload,
    /// Goes along with [`Says::Upload`] and says nothing alone.
    Beside,
}

/// What an upload's text can say it is, that the song under its name may not be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Thing {
    Cover,
    Tribute,
    Karaoke,
    /// Two songs over each other, or many behind each other.
    Mashup,
    /// How it is played, or a track to play along with.
    Lesson,
    /// Somebody talks over it, or makes fun of it.
    Reaction,
    /// Made again with other sounds: 8-bit, a music box.
    Arranged,
    Live,
    /// Slowed, sped up and nightcore too.
    Remix,
    Instrumental,
    Acoustic,
    Demo,
}

impl Thing {
    /// What the artist's own release of a song never is.
    pub(crate) const fn is_never_the_artists(self) -> bool {
        matches!(self, Self::Cover | Self::Tribute | Self::Karaoke | Self::Lesson | Self::Reaction | Self::Arranged)
    }
}

/// Words that say so wherever they stand in an upload's text; those of [`TABLE`] do too ([`Text::things`]).
#[rustfmt::skip]
const THINGS: &[(Thing, Words)] = &[
    (Thing::Cover, &["covers", "covered", "coverband", "cover version", "versao cover", "version cover"]),
    (Thing::Tribute, &[
        "tribute", "tributes", "tributo", "homenaje", "hommage", "in the style of", "as made famous by", "made famous by",
        "originally performed by", "トリビュート",
    ]),
    (Thing::Mashup, &["vs", "versus", "mashup", "mashups", "mash up", "medley", "megamix", "minimix"]),
    (Thing::Lesson, &[
        "lesson", "lessons", "tutorial", "how to play", "play along", "playalong", "backing track", "backing tracks",
        "drumless", "without drums", "no drums", "without bass", "without vocals", "no vocals", "vocals only",
        "isolated", "guitar tab", "guitar tabs", "bass tab", "bass tabs", "leccion", "como tocar", "aula de",
    ]),
    (Thing::Reaction, &["reaction", "reacts", "reacting", "reaccion", "reacciona", "parody", "parodia", "parodie"]),
    (Thing::Arranged, &[
        "8 bit", "8bit", "16 bit", "16bit", "chiptune", "chiptunes", "music box", "lullaby version", "lullaby rendition",
        "piano version", "piano arrangement", "piano collections", "orchestral version", "synthesia", "1 hour", "10 hours", "1 hora",
    ]),
];

/// Whether a word is "official", in some language.
pub(crate) fn is_official_word(word: &str) -> bool {
    Text { plain: format!(" {word} "), marked: format!(" {word} ") }.says_official()
}

/// Lower case, without accents in Latin script. "…*": the word starts so. Several words: that phrase.
type Words = &'static [&'static str];

/// The first group that fits names the version, so the order counts: "acoustic cover" is a cover,
/// "live remix" is live.
#[rustfmt::skip]
const TABLE: &[(Says, Words)] = &[
    (Says::Version(Is::Live), &[
        "live", "in concert", "livemitschnitt", "liveaufnahme", // English, German, Dutch
        "directo", "en directo", "en vivo", "en concierto", // Spanish, Galician
        "directe", "en directe", "en viu", // Catalan
        "zuzenean", "zuzeneko*", // Basque
        "dal vivo", "in concerto", // Italian
        "ao vivo", "em concerto", // Portuguese
        "en direct", "en concert", "en public", // French
        "im konzert", "konzertmitschnitt", // German
        "konsert", "paa konsert", "pa konsert", "pa scen", // Scandinavian
        "na zywo", "koncert", // Polish
        "вживую", "живьем", "живьём", "живой звук", "живое выступление", "концерт", // Russian
        "ライブ", "ライヴ", "生演奏", // Japanese
        "라이브", // Korean
        "canlı", "canli", "canlı performans", "konser", // Turkish
        "ζωντανά", "ζωντανα", "ζωντανή", "ζωντανη", // Greek
        "现场", "現場", // Chinese
    ]),
    (Says::Version(Is::Cover), &[
        "cover", "кавер", "カバー", "カヴァー", "歌ってみた", "커버", "coverversion", "διασκευή", "διασκευη",
    ]),
    (Says::Version(Is::Demo), &["demo", "demos", "maqueta", "maketa", "demoversion", "demotape", "демо", "デモ", "데모"]),
    (Says::Version(Is::Acoustic), &[
        "acoustic", "acustic*", "acoustique", "akustik*", "akustisch*", "akustisk*", "akustycz*", "akoestisch*",
        "unplugged", "акустик*", "акустич*", "アコースティック", "弾き語り", "어쿠스틱", "ακουστικ*",
    ]),
    (Says::Version(Is::Instrumental), &[
        "instrumental", "instrumentals", "instrumentale", "instrumentala", "strumentale", "instrumentaal", "instrumentalny",
        "instrumentalna", "enstrumantal", "инструментал*", "インストゥルメンタル", "インスト", "연주곡", "ορχηστρικ*",
    ]),
    (Says::Version(Is::ACappella), &["a cappella", "a capella", "acapella", "acappella", "а капелла", "アカペラ", "아카펠라"]),
    (Says::Version(Is::Karaoke), &["karaoke", "караоке", "カラオケ", "노래방"]),
    (Says::Version(Is::ReRecording), &[
        "rerecord*", "re record*", "taylor s version", "taylors version", "regraba*", "regrava*",
        "neuaufnahme",
    ]),
    // Different mixes; the word "mix" in them is not a remix.
    (Says::Version(Is::Other), &["mono", "stereo"]),
    (Says::Version(Is::Remix), &[
        "remix*", "rmx", "mix", "dub", "remezcla", "ремикс", "リミックス", "리믹스",
        "bootleg", "mashup", "mash up", "rework", "reworked", "reedit", "re edit", "flip",
        "slowed", "reverb", "reverbed", "sped up", "speed up", "nightcore", "daycore", "pitched", "raised pitch",
        "8d audio", "bass boosted",
    ]),
    (Says::Version(Is::Edit), &["edit", "radio version", "single version", "version radio", "version single", "radioversion",
        "versione radio", "versione singolo", "version sencillo", "versao single", "versao radio"]),
    (Says::Remaster, &["remaster*", "rimaster*", "ремастер*", "リマスター", "리마스터"]),
    (Says::Edition, &[
        "deluxe", "edition", "edicion", "edicio", "edicao", "edizione", "editie", "expanded", "anniversary",
        "aniversario", "aniversari", "anniversario", "anniversaire", "jubilaum*", "bonus", "reissue", "reedicion",
        "collector", "издание",
    ]),
    (Says::Upload, OFFICIAL),
    (Says::Upload, &[
        "video", "videos", "videoclip*", "videoklip*", "clip", "clipe", "klip", "bideoa", "bideoklipa", "musikvideo",
        "musikkvideo", "teledysk", "видео", "видеоклип", "клип", "ミュージックビデオ", "뮤직비디오", "뮤비", "βίντεο", "βιντεο",
        "mv", "m v", "pv", "audio", "аудио", "오디오",
        "lyric", "lyrics", "letra", "letras", "lletra", "hitzak", "testo", "paroles", "songtext", "songtekst", "текст",
        "歌詞", "가사", "sozleri", "sözleri", "στίχοι", "στιχοι", "legendado", "subtitulado", "subtitulada", "subtitulos",
        "visualizer", "visualiser", "visualizador",
        "hd", "hq", "4k", "8k", "uhd", "360p", "480p", "720p", "1080p", "1440p", "2160p", "60fps",
    ]),
    (Says::Beside, &[
        "music", "musical", "musicale", "visual", "with", "con", "com", "avec", "mit", "met", "med", "amb", "и", "с", "y", "and",
        "full", "completo", "completa", "new", "nuevo", "high", "quality", "alta", "calidad", "definicion", "definition",
        "付き",
    ]),
];

#[rustfmt::skip]
const OFFICIAL: Words = &[
    "official", "oficial", "oficiala", "ofiziala", "ufficiale", "officiel", "officielle", "offiziell*", "officiele",
    "officiell", "officiellt", "offisiell", "oficjaln*", "официальн*", "公式", "공식", "resmi", "επίσημο", "επισημο",
];

/// Picture and sound quality: never a name, wherever it stands.
const QUALITY: Words = &["hd", "hq", "4k", "8k", "uhd", "360p", "480p", "720p", "1080p", "1440p", "2160p", "60fps"];

/// Behind "live" or "directo" they make a sentence of it: "Live and Let Die", "Directo al corazón".
const GOES_ON: Words = &[
    "and", "to", "for", "forever", "your", "my", "it", "like", "fast", "free", "wire", "is", "al", "a", "hacia",
    "till", "until", "through", "without", "the",
];

/// Beside "bootleg" they tell of a concert somebody taped or of a series, and not of a remix.
const TAPED: &[&str] = &["official", "series"];

/// The song as its album has it, all of a decoration: it says only that others exist.
const PLAIN: Words = &[
    "album version",
    "original album version",
    "lp version",
    "original version",
    "original mix",
    "albumversion",
    "originalversion",
    "version original",
    "version album",
    "version del album",
    "version originale",
    "versione originale",
    "versione album",
    "versione dell album",
    "versao original",
    "versao album",
    "versao do album",
];

/// Words around a take's kind that don't tell one from another: "Single Version", "Live at the …".
const BESIDE_A_TAKE: Words = &[
    "version", "ver", "single", "radio", "take", "track", "full", "the", "a", "an", "at", "in", "from", "on", "of",
    "to", "en", "el", "la", "de", "del", "by",
];

/// "remastered", "remasterizado", "rimasterizzato", from a folded text.
pub(crate) fn is_remaster(word: &str) -> bool {
    word.starts_with("remaster") || word.starts_with("rimaster")
}

fn is_year(word: &str) -> bool {
    word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit())
}

/// A text by its words, with accents and without, to look them up in.
pub(crate) struct Text {
    plain: String,
    marked: String,
}

fn spaced(s: &str) -> String {
    let words: Vec<&str> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    format!(" {} ", words.join(" "))
}

/// Scripts written without spaces: their words are looked for inside others.
fn unspaced(word: &str) -> bool {
    word.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}'))
}

/// Whether nothing is left of a word without spaces once the words about uploads are out of it.
fn only_upload_words(word: &str) -> bool {
    let mut known: Vec<&str> = TABLE
        .iter()
        .filter(|(says, _)| matches!(says, Says::Upload | Says::Beside))
        .flat_map(|(_, words)| words.iter().copied().filter(|w| unspaced(w)))
        .collect();
    known.sort_unstable_by_key(|w| std::cmp::Reverse(w.len()));
    known.iter().fold(word.to_owned(), |left, w| left.replace(w, "")).is_empty()
}

impl Text {
    pub(crate) fn of(s: &str) -> Self {
        Self { plain: spaced(&fold(s)), marked: spaced(&normalise(s)) }
    }

    pub(crate) fn words(&self) -> Vec<&str> {
        self.plain.split_whitespace().collect()
    }

    fn has(&self, word: &str) -> bool {
        if unspaced(word) {
            return self.marked.contains(word);
        }
        if word == "bootleg" && self.words().iter().any(|w| TAPED.contains(w)) {
            return false;
        }
        // "(DJ Kite Flip)" is a remix; "Flip" and "(Flip the Page)" are names.
        if word == "flip" && (self.words().len() < 2 || self.words().last() != Some(&"flip")) {
            return false;
        }
        let sought = match word.strip_suffix('*') {
            Some(start) => format!(" {start}"),
            None => format!(" {word} "),
        };
        let found = |t: &str| {
            if !matches!(word, "live" | "directo" | "directe") {
                return t.contains(&sought);
            }
            t.match_indices(&sought).any(|(at, _)| {
                let next = t[at + sought.len()..].split(' ').next().unwrap_or_default();
                !GOES_ON.contains(&next)
            })
        };
        found(&self.plain) || found(&self.marked)
    }

    /// The words that say more than what kind of take or edition it is: a name, a place, a day. A year beside
    /// "remastered" is the remaster's.
    pub(crate) fn telling(&self) -> BTreeSet<String> {
        let words = self.words();
        let remastered = words.iter().any(|w| is_remaster(w));
        let of_table = |word: &str| {
            let alone = Self { plain: format!(" {word} "), marked: format!(" {word} ") };
            word == "flip" || TABLE.iter().any(|(_, words)| words.iter().any(|w| alone.has(w)))
        };
        let says_nothing = |w: &str| BESIDE_A_TAKE.contains(&w) || of_table(w) || remastered && is_year(w);
        words.into_iter().filter(|w| !says_nothing(w)).map(str::to_owned).collect()
    }

    /// "2011" of "2011 Mix", an edition's own mix; "Kite Mix" and "2011 Kite Mix" are somebody's.
    pub(crate) fn year_of_mix(&self) -> Option<String> {
        match self.words()[..] {
            [year, "mix"] if is_year(year) => Some(year.to_owned()),
            _ => None,
        }
    }

    /// What it says, by the first group of the table one of whose words it has; what tells of an
    /// upload is asked with [`Text::is_about_upload`].
    pub(crate) fn says(&self) -> Option<Says> {
        TABLE
            .iter()
            .filter(|(says, _)| !matches!(says, Says::Upload | Says::Beside))
            .find(|(_, words)| words.iter().any(|w| self.has(w)))
            .map(|(says, _)| *says)
    }

    /// Everything it says the recording is, anywhere in it: an upload has one text for all.
    pub(crate) fn things(&self) -> BTreeSet<Thing> {
        // "Original Mix" is the song itself.
        let plain = |t: &str| PLAIN.iter().fold(t.to_owned(), |t, w| t.replace(&format!(" {w} "), " "));
        let text = Self { plain: plain(&self.plain), marked: plain(&self.marked) };
        let of_version = |says: &Says| match says {
            Says::Version(Is::Live) => Some(Thing::Live),
            Says::Version(Is::Cover) => Some(Thing::Cover),
            Says::Version(Is::Remix) => Some(Thing::Remix),
            Says::Version(Is::Karaoke) => Some(Thing::Karaoke),
            Says::Version(Is::Instrumental) => Some(Thing::Instrumental),
            Says::Version(Is::Acoustic) => Some(Thing::Acoustic),
            Says::Version(Is::Demo) => Some(Thing::Demo),
            _ => None,
        };
        let versions = TABLE.iter().filter_map(|(says, words)| Some((of_version(says)?, words)));
        let all = versions.chain(THINGS.iter().map(|(thing, words)| (*thing, words)));
        all.filter(|(_, words)| words.iter().any(|w| text.has(w))).map(|(thing, _)| thing).collect()
    }

    /// Whether an edition is named, whatever else it says: "(2004 Remix / Expanded Edition)".
    pub(crate) fn says_edition(&self) -> bool {
        TABLE.iter().any(|(says, words)| *says == Says::Edition && words.iter().any(|w| self.has(w)))
    }

    /// Whether a phrase of several words in it names a concert ("Ao Vivo em Lisboa"): one word may
    /// be part of an album's name.
    pub(crate) fn has_live_phrase(&self) -> bool {
        let live = TABLE.iter().find(|(says, _)| *says == Says::Version(Is::Live));
        live.is_some_and(|(_, words)| words.iter().any(|w| w.contains(' ') && self.has(w)))
    }

    /// Whether every word is about the upload: "Official Music Video", "HD", "con letra". "Live
    /// Video", "Full Ver." and "HD Remaster" say something of the song too.
    pub(crate) fn is_about_upload(&self) -> bool {
        let of = |says: Says, word: &str| {
            let word = Self { plain: format!(" {word} "), marked: format!(" {word} ") };
            TABLE.iter().filter(|(s, _)| *s == says).any(|(_, words)| words.iter().any(|w| word.has(w)))
        };
        // "M/V" is two words here. "Free Download" is about the upload; "Free" and "Download" are songs.
        let marked =
            [" m v ", " free download ", " free dl "].iter().fold(self.marked.clone(), |t, w| t.replace(w, " mv "));
        let mut any = false;
        for w in marked.split_whitespace() {
            if unspaced(w) {
                // One word to the eye: all of it must be made of such words ("公式ライブ映像" isn't).
                if !only_upload_words(w) {
                    return false;
                }
                any = true;
                continue;
            }
            let bare = fold(w);
            if of(Says::Upload, w) || of(Says::Upload, &bare) {
                any = true;
            } else if !of(Says::Beside, w) && !of(Says::Beside, &bare) {
                return false;
            }
        }
        any
    }

    /// Whether it says no more than that this is the plain take: "Album Version".
    pub(crate) fn is_plain_take(&self) -> bool {
        PLAIN.contains(&self.plain.trim())
    }

    /// Whether one of its words is "official", in some language.
    pub(crate) fn says_official(&self) -> bool {
        OFFICIAL.iter().any(|w| self.has(w))
    }

    pub(crate) fn is_quality(&self) -> bool {
        let words = self.words();
        !words.is_empty() && words.iter().all(|w| QUALITY.contains(w))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_concert_is_one_in_every_language() {
        for t in [
            "Live",
            "En directo",
            "Directo Revenidas 2024",
            "En vivo",
            "En directe",
            "Zuzenean",
            "Dal vivo",
            "Ao Vivo",
            "En concert",
            "Im Konzert",
            "Na żywo",
            "Вживую",
            "武道館ライブ",
            "라이브",
            "Canlı",
            "Ζωντανά",
        ] {
            assert_eq!(Text::of(t).says(), Some(Says::Version(Is::Live)), "{t}");
        }
    }

    #[test]
    fn a_sentence_with_the_word_is_a_name() {
        for t in ["Live and Let Die", "Directo al corazón", "Live Forever", "Live Your Life"] {
            assert_eq!(Text::of(t).says(), None, "{t}");
        }
    }

    #[test]
    fn versions_are_told_in_other_languages() {
        for (t, v) in [
            ("Versión Acústica", Is::Acoustic),
            ("Akustische Version", Is::Acoustic),
            ("Акустическая версия", Is::Acoustic),
            ("Maqueta", Is::Demo),
            ("Strumentale", Is::Instrumental),
            ("Remezcla", Is::Remix),
            ("Versione singolo", Is::Edit),
            ("Regrabación 2020", Is::ReRecording),
            ("カラオケ", Is::Karaoke),
            ("a cappella", Is::ACappella),
        ] {
            assert_eq!(Text::of(t).says(), Some(Says::Version(v)), "{t}");
        }
    }

    #[test]
    fn what_uploaders_make_of_a_song_is_no_longer_the_song() {
        for t in [
            "Slowed + Reverb",
            "Slowed & Reverbed",
            "Sped Up",
            "Nightcore",
            "DJ Kite Bootleg",
            "Kite Mashup",
            "Rework",
            "KITE flip",
        ] {
            assert_eq!(Text::of(t).says(), Some(Says::Version(Is::Remix)), "{t}");
        }
        for t in
            ["Official Bootleg", "The Bootleg Series Vol. 5", "Reverberation", "Slow", "Speed", "Flip", "Flip the Page"]
        {
            assert_eq!(Text::of(t).says(), None, "{t}");
        }
        assert_eq!(Text::of("Live Bootleg").says(), Some(Says::Version(Is::Live)));
    }

    #[test]
    fn what_is_only_about_the_upload() {
        for t in [
            "Video Oficial",
            "Vídeo oficial",
            "Audio Oficial",
            "Videoclip oficial",
            "Video Ufficiale",
            "Clip officiel",
            "Offizielles Video",
            "Officiële video",
            "Oficjalny Teledysk",
            "Официальный клип",
            "公式ミュージックビデオ",
            "歌詞付き",
            "공식 뮤직비디오",
            "Resmi Klip",
            "Con letra",
            "M/V",
            "4K HD",
            "Lyric Video",
            "Official Visual Video",
            "FREE DOWNLOAD",
            "Free DL",
            "Official Video 1440p",
        ] {
            assert!(Text::of(t).is_about_upload(), "{t}");
        }
        for t in [
            "Live Video",
            "Full Ver.",
            "HD Remaster",
            "Con Te Partirò",
            "New",
            "Free",
            "Download",
            "Visual",
            "公式ライブ映像",
            "Video Killed the Radio Star",
            "",
        ] {
            assert!(!Text::of(t).is_about_upload(), "{t}");
        }
    }
}
