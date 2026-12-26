use std::time::Instant;

use super::*;

/// The song the owner showed, whose lines were cut at the wrong places.
#[test]
fn a_songs_lines_are_cut_into_words() {
    let song = [
        ("時は雲をつくような 波をたて襲うよ", "Toki wa kumo o tsuku you na nami o tate osou yo"),
        ("消されて夜道を這う 声たちに応えて", "Kesarete yomichi o hau koe-tachi ni kotaete"),
        (
            "忘れはしないキミのことは かなわぬ道になおひとり立ち",
            "Wasure wa shinai kimi no koto wa kanawanu michi ni nao hitori tachi",
        ),
        ("撃たれた鳥のような 優雅さで雨に耐え", "Utareta tori no you na yuugasa de ame ni tae"),
        ("癒えない地上の血に 洗われて眠る", "Ienai chijou no chi ni arawarete nemuru"),
        ("星よ壮絶に 物語れこの夜を", "Hoshi yo souzetsu ni monogatare kono yoru o"),
        ("消えない声よ今 蘇れ力へと", "Kienai koe yo ima yomigaere chikara e to"),
        ("聞けよ風さえ泣き そびえ立つ影の塔", "Kike yo kaze sae naki sobietatsu kage no tou"),
        ("撃たれて夜道を這う キミに灯をともせよ", "Utarete yomichi o hau kimi ni hi o tomose yo"),
    ];
    for (line, latin) in song {
        assert_eq!(romanise(line).as_deref(), Some(latin), "{line}");
    }
    let lines: Vec<String> = song.iter().map(|(line, _)| (*line).to_owned()).collect();
    assert_eq!(romanise_all(&lines).len(), song.len(), "a reading for each line");
}

/// Old texts and ordinary phrases of songs: how each is read was checked by hand (`lines.tsv`).
#[test]
fn phrases_of_songs_are_read_as_people_write_them() {
    let wrong: Vec<String> = include_str!("lines.tsv")
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .filter_map(|(line, latin)| {
            let said = romanise(line).unwrap_or_default();
            (said != latin).then(|| format!("{line}: {said}, not {latin}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn names() {
    for (name, latin) in [
        ("いとうかなこ", "Itoukanako"),
        ("インフェルノ", "Inferuno"),
        ("覚醒", "Kakusei"),
        ("椎名林檎", "Shiina ringo"),
        ("東京事変", "Toukyou jihen"),
        ("坂本龍一", "Sakamoto ryuuichi"),
        ("ｷﾐのうた", "Kimi no uta"),
        ("Кино", "Kino"),
        ("我爱你", "Wo ai ni"),
    ] {
        assert_eq!(romanise(name).as_deref(), Some(latin), "{name}");
    }
    assert_eq!(romanise("Björk"), None);
    assert_eq!(reading("いとうかなこ", ["Ito, Kanako"]), "Ito, Kanako", "a given name goes first");
}

#[test]
fn what_stands_around_the_words_stays() {
    for (text, latin) in [
        ("BABY 君は「夢」を見た（Yeah）", "BABY kimi wa \"yume\" o mita (Yeah)"),
        ("涙-namida- 〜夜〜", "Namida-namida- ~yoru~"),
        ("Zoëの歌…♪", "Zoë no uta…♪"),
        ("夢・愛", "Yume ai"),
        ("サヨナラ 안녕", "Sayonara annyeong"),
    ] {
        assert_eq!(romanise(text).as_deref(), Some(latin), "{text}");
    }
}

#[test]
fn one_song_is_read_in_one_language() {
    let read = |lines: &[&str]| romanise_all(&lines.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>());
    let chinese = read(&["你问我爱你有多深", "我爱你有几分", "天空", "Oh baby", ""]);
    assert_eq!(chinese[2].as_deref(), Some("Tian kong"));
    assert_eq!((chinese[3].as_ref(), chinese[4].as_ref()), (None, None));
    let japanese = read(&["君を待つ", "天空", "消えない声"]);
    assert_eq!(japanese[1].as_deref(), Some("Tenkuu"));
}

/// A text of any shape is read, however odd, and none is slow.
#[test]
fn anything_is_read_and_a_song_takes_no_time() {
    for text in
        ["っ", "ー", "んん", "々", "〇", "ゞヽ", "ヶ月", "𠮷野家", "ｱ", "゛", "あ゙", "1２三", "ﾊﾟ", "ゎゕゖヷ", "倖"]
    {
        let _ = romanise(text);
    }
    romanise("夜");
    let song: Vec<String> = include_str!("lines.tsv").lines().take(60).map(str::to_owned).collect();
    let started = Instant::now();
    assert_eq!(romanise_all(&song).len(), 60);
    let took = started.elapsed();
    println!("60 lines: {took:?}");
    assert!(took.as_millis() < 1500, "{took:?}, even unoptimised");
    let started = Instant::now();
    assert!(romanise(&"すもももももももものうち".repeat(300)).is_some());
    assert!(started.elapsed().as_secs() < 5, "a long line without a space");
}
