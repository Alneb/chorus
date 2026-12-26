//! Chinese as pinyin, a space between the syllables, no tone marks. Han characters are Japanese or Chinese, and the
//! reading differs altogether: a text with kana is Japanese, and one of Han characters alone is Chinese when it has
//! characters or words Japanese doesn't.

use crate::romanise::{is_han, is_kana};

/// Never written in Japanese: words of everyday Chinese, and simplified characters songs are full of. Checked
/// against JIS X 0208; the few that are in it stand in no word of today without kana.
const CHINESE: &str = "你妳您们這这們沒麼梦听从吗嗎吧啦嗯咱她谁说說还让给爱为对开时间过难风飞东车头见觉亲边变么哪啊呢该谢请话语诉认识记词\
    欢乐伤许怀岁离别热阳阴丽红绿蓝银铁钟门问闻闭闪闹应灵现实发疯远进运连迟选逻辑终结绝续缘经纪级线织细约\
    继绪编缠罗总惊忆恼荡满灭滚泽济润涨鸟鸣鸡鸭鹰龙马驾骑骗骂华苏兰艺节药萧蓦虽蚁补袭规视觅览讲诗试诚误谎\
    谈调谅谜贝负财责败货质贪贫购贯贱贴贵贷费贺资赏赐赛赶趋跃轮软轰轻载较辈辉输达迁迈违适邻释针钓钢钥钱铃\
    铅铜锁锅错键镜长闲闷阵际陆陈险隐雾顶顺须顾顿预领颜额饭饮饰饱馆";
/// In both languages, but two of them in one short text without kana are Chinese.
const COMMON: &str = "的我了是在就也很要和到不有都会想心里再只被把那";

/// Whether this text alone is Chinese. A title of a few characters may tell nothing: it is Japanese then.
pub fn is_chinese(text: &str) -> bool {
    if text.chars().any(is_kana) {
        return false;
    }
    let mut common = COMMON.chars().filter(|c| text.contains(*c));
    text.chars().any(|c| CHINESE.contains(c))
        || (text.contains(['的', '我', '了', '是', '很']) && common.nth(1).is_some())
}

/// Whether the texts, the lines of one song or the names on one page, are Chinese together: then a line that alone
/// would tell nothing is too. Not when more than a few have kana.
pub fn are_chinese<'a>(texts: impl IntoIterator<Item = &'a str>) -> bool {
    let (mut kana, mut han, mut chinese) = (0_usize, 0_usize, 0_usize);
    for text in texts {
        if text.chars().any(is_kana) {
            kana += 1;
        } else if text.chars().any(is_han) {
            han += 1;
            chinese += usize::from(is_chinese(text));
        }
    }
    chinese * 4 >= han.max(1) && han >= kana * 4
}

/// Characters with several readings, in the words that have the rarer one.
const WORDS: [(&str, &str); 25] = [
    ("觉得", "jue de"),
    ("覺得", "jue de"),
    ("睡觉", "shui jiao"),
    ("睡覺", "shui jiao"),
    ("音乐", "yin yue"),
    ("音樂", "yin yue"),
    ("长大", "zhang da"),
    ("長大", "zhang da"),
    ("成长", "cheng zhang"),
    ("成長", "cheng zhang"),
    ("银行", "yin hang"),
    ("銀行", "yin hang"),
    ("重新", "chong xin"),
    ("重来", "chong lai"),
    ("重來", "chong lai"),
    ("重逢", "chong feng"),
    ("得到", "de dao"),
    ("值得", "zhi de"),
    ("大地", "da di"),
    ("天地", "tian di"),
    ("土地", "tu di"),
    ("地方", "di fang"),
    ("地球", "di qiu"),
    ("目的", "mu di"),
    ("为了", "wei le"),
];

/// Characters read otherwise than the table has them, or whose ü it writes as u.
fn syllable(c: char) -> Option<&'static str> {
    Some(match c {
        '的' | '地' | '得' => "de",
        '了' => "le",
        '着' | '著' => "zhe",
        '长' | '長' => "chang",
        '乐' | '樂' => "le",
        '还' | '還' => "hai",
        '都' => "dou",
        '没' | '沒' => "mei",
        '女' => "nü",
        '绿' | '綠' | '旅' | '律' | '虑' | '慮' | '侣' | '侶' | '缕' | '縷' | '屡' | '屢' | '滤' | '吕' | '呂'
        | '驴' => "lü",
        _ => return None,
    })
}

/// Every Han character as its syllable, spaced; anything else as it is.
pub fn pinyin(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut rest = text;
    let mut after_han = false;
    while let Some(c) = rest.chars().next() {
        let word = WORDS.iter().find(|(w, _)| rest.starts_with(w));
        let han = is_han(c);
        // Between syllables, and between them and the letters beside them.
        if (han || after_han) && (han || c.is_alphanumeric()) && out.ends_with(|b: char| b.is_alphanumeric()) {
            out.push(' ');
        }
        if let Some((written, said)) = word {
            out.push_str(said);
            rest = &rest[written.len()..];
        } else {
            match syllable(c) {
                Some(said) => out.push_str(said),
                None if han => out.push_str(&any_ascii::any_ascii_char(c).to_lowercase()),
                None => out.push(c),
            }
            rest = &rest[c.len_utf8()..];
        }
        after_han = han;
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::romanise::{romanise, romanise_by, simple_japanese};

    use super::*;

    #[test]
    fn chinese_is_read_as_pinyin() {
        for (text, latin) in [
            ("你好，世界！", "Ni hao, shi jie!"),
            ("我爱你", "Wo ai ni"),
            ("月亮代表我的心", "Yue liang dai biao wo de xin"),
            ("我觉得很快乐", "Wo jue de hen kuai le"),
            ("love你", "Love ni"),
        ] {
            assert_eq!(romanise(text).as_deref(), Some(latin), "{text}");
        }
    }

    #[test]
    fn a_line_that_tells_nothing_follows_its_song() {
        let song = ["你问我爱你有多深", "我爱你有几分", "轻轻的一个吻", "明月千里", "天空"];
        assert!(are_chinese(song));
        assert_eq!(romanise_by("天空", true, simple_japanese).as_deref(), Some("Tian kong"));
        assert_eq!(romanise("天空").as_deref(), Some("Tenkuu"), "alone it is Japanese");
    }

    #[test]
    fn japanese_without_kana_stays_japanese() {
        for name in
            ["覚醒", "東京事変", "椎名林檎", "目的地", "不可思議", "時間旅行", "世界平和", "静寂", "千本桜", "彼女"]
        {
            assert!(!is_chinese(name), "{name}");
        }
        assert!(!are_chinese(["覚醒", "千本桜", "夜に駆ける", "我爱你"]), "a page of names");
        assert!(!are_chinese(["君の名は", "最強", "僕は歌う", "消えない声"]), "a Japanese song");
        assert!(!are_chinese([]));
    }
}
