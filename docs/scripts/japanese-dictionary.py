#!/usr/bin/env python3
"""Makes crates/chorus-readings/data/japanese.bin.gz, the dictionary chorus reads Japanese with, out of the IPA
dictionary's source. Run by hand when the dictionary or the rules below change; the result is committed, so no build
downloads anything.

    curl -LO http://deb.debian.org/debian/pool/main/m/mecab-ipadic/mecab-ipadic_2.7.0-20070801+main.orig.tar.gz
    python3 docs/scripts/japanese-dictionary.py mecab-ipadic_2.7.0-20070801+main.orig.tar.gz

What is kept of each word: how it is written, its grammatical context (one number: left and right are the same in this
dictionary), its cost, how it joins its neighbours in Latin letters (`JOINS`), and its reading. The layout is read by
crates/chorus-readings/src/dictionary.rs; numbers are little-endian:

    u32 contexts, u32 words, contexts² × i16 connection costs, then a column each:
    bytes shared with the word before (u8), bytes that follow (u8), context (u16), cost (i16), how it joins (u8),
    length of the reading (u8), the written bytes, the readings (one byte a kana: its place after U+30A0;
    0 a space, 0x60 a hyphen)
"""
import gzip
import hashlib
import io
import struct
import sys
import tarfile
from pathlib import Path

SHA256 = "b62f527d881c504576baed9c6ef6561554658b175ce6ae0096a60307e49e3523"
OUT = Path(__file__).resolve().parents[2] / "crates/chorus-readings/data/japanese.bin.gz"

# In the order of `Join` in dictionary.rs.
JOINS = ["word", "particle", "ending", "not", "copula", "te", "iru", "helper", "person", "prefix", "number", "noun-n",
         "question", "verb", "stem"]

NOUN, PRONOUN, COUNTRY, SUFFIX = 1285, 1306, 1294, 1298  # contexts of the dictionary
# How words are read in songs, where the dictionary, made from newspapers, has another reading first or none:
# written, reading, context, cost (the lower, the likelier; what is there already costs 3,000 to 12,000).
SONGS = [
    ("灯", "ヒ", NOUN, 3700), ("日本", "ニホン", COUNTRY, 3400), ("様", "サマ", NOUN, 6500), ("側", "ソバ", NOUN, 4000),
    ("傍", "ソバ", NOUN, 3000), ("貴女", "アナタ", PRONOUN, 3000), ("身体", "カラダ", NOUN, 3000),
    ("掌", "テノヒラ", NOUN, 3000), ("標", "シルシ", NOUN, 3500), ("百合", "ユリ", NOUN, 3000),
    ("倖せ", "シアワセ", NOUN, 3000), ("台詞", "セリフ", NOUN, 3000), ("頃", "コロ", NOUN, 3000),
    ("後", "アト", NOUN, 4000), ("獣", "ケモノ", NOUN, 3000), ("罰", "バツ", NOUN, 3000), ("紅", "クレナイ", NOUN, 3000),
    ("度", "タビ", NOUN, 4000), ("数多", "アマタ", NOUN, 3000), ("間", "アイダ", NOUN, 4000),
    ("二人", "フタリ", NOUN, 500), ("一人", "ヒトリ", NOUN, 500), ("僕等", "ボクラ", PRONOUN, 3000),
    ("千本桜", "センボンザクラ", NOUN, 3000), ("色", "イロ", SUFFIX, 5000),
    ("二十歳", "ハタチ", NOUN, 500), ("十分", "ジュウブン", NOUN, 500), ("御心", "ミココロ", NOUN, 3000),
    ("我等", "ワレラ", PRONOUN, 3000), ("雨音", "アマオト", NOUN, 3000), ("陽だまり", "ヒダマリ", NOUN, 3000),
    ("街明かり", "マチアカリ", NOUN, 3000), ("御伽噺", "オトギバナシ", NOUN, 3000), ("秋桜", "コスモス", NOUN, 3000),
    ("蒲公英", "タンポポ", NOUN, 3000), ("永久", "トワ", NOUN, 3000), ("艶やか", "ツヤヤカ", NOUN, 3000),
    ("軀", "カラダ", NOUN, 3000), ("もののけ", "モノノケ", NOUN, 3000),
]
# Spellings songs have and the dictionary lacks, each with one it knows of the same word, in all its forms.
SPELLINGS = {
    "彷徨う": "さまよう", "煌く": "煌めく", "失くす": "無くす", "愛おしい": "いとおしい", "堕とす": "落とす", "慄く": "おののく",
    "摑む": "掴む", "繫ぐ": "繋ぐ", "傷付く": "傷つく", "此の": "この", "其れ": "それ", "其処": "そこ",
}
# One word to the dictionary that people write as several.
APART = {"もう一度": "モウ イチド", "二度と": "ニド ト", "もう少し": "モウ スコシ", "ても": "テ モ"}
# Written as one word in the dictionary for no reason but the newspapers' titles: left out.
NOT_WORDS = {"ひとり立ち"}

NOT = ("ない", "無い", "ねえ")
SMALL_WORDS = ("て", "で", "ば", "ちゃ", "ちゃあ", "じゃ", "たって", "だって", "つつ", "ながら", "ても", "でも", "たり", "だり")
CONTRACTED = ("いる", "てる", "でる", "とる", "ちゃう", "じゃう", "ちまう", "とく", "どく", "てく", "ちゃる")
COPULAS = ("だ", "です", "らしい", "べし", "じゃ", "や", "ある", "なり", "たり", "ごとし", "如し", "っす", "じゃん", "じゃン", "やん",
           "どす", "ござる", "御座る")
# Beside kana in a reading: where it is written apart, or with a hyphen.
SIGNS = {" ": 0, "-": 0x60}
QUESTIONS = ("何", "なに", "誰", "だれ", "どこ", "何処", "いつ", "どれ")


def joins(f):
    """How the word of the features `f` stands to the words beside it."""
    written, kind, sub, more, base = f[0], f[4], f[5], f[6], f[10]
    if kind == "助詞":
        if sub not in ("接続助詞", "並立助詞") or written not in SMALL_WORDS:
            return "particle"
        return "te" if written in ("て", "で") else "ending"
    if kind == "助動詞":
        return "not" if base in NOT else "copula" if base in COPULAS else "ending"
    if kind in ("動詞", "形容詞"):
        if base in NOT:
            return "not"
        if sub == "接尾":
            return "ending"
        if sub == "非自立" and base not in ("いい", "よい", "良い", "ほしい", "欲しい"):
            return "iru" if base in CONTRACTED else "helper"
        if base in ("合う", "合える"):
            return "helper"
        if kind == "動詞":
            return "stem" if f[9] == "連用形" and (f[11][-1] in "イキギシチニビミリ") else "verb"
    if kind == "名詞":
        if more == "人名" and sub == "接尾" or written in ("たち", "達") and sub == "接尾":
            return "person"
        if sub == "接尾" or sub == "非自立" and written == "ん":
            return "noun-n" if written == "ん" else "ending"
        if sub == "数":
            return "number"
    if kind == "名詞" and written in QUESTIONS:
        return "question"
    return "prefix" if kind == "接頭詞" else "word"


def reading(f):
    """The reading as written in kana, but particles as they are said: は is ワ, へ is エ."""
    said = f[11]
    if len(said) == len(f[12]):
        said = "".join(p if (r, p) in (("ハ", "ワ"), ("ヘ", "エ")) else r for r, p in zip(said, f[12]))
    said = said.translate({ord(h): ord(h) + 0x60 for h in map(chr, range(0x3041, 0x3097))})
    if f[4] == "助詞" and f[6] == "連語" and said[0] in "トニヲ":
        said = f"{said[0]} {said[1:]}"
    said = said.replace("ッテイウ", "ッテ イウ")
    if f[5] == "代名詞" and f[0].endswith(("達", "たち")):
        said = f"{said[:-2]}-{said[-2:]}"
    said = "デ モ" if f[0] == "でも" and f[5] == "接続助詞" else APART.get(f[0], said)
    return said if all("ァ" <= c <= "ー" or c in SIGNS for c in said) else ""


def rows(tar):
    """The dictionary's words, field by field."""
    for m in tar.getmembers():
        for line in tar.extractfile(m).read().decode("euc_jp").splitlines() if m.name.endswith(".csv") else []:
            f = line.split(",")
            if len(f) != 13 or f[1] != f[2]:
                raise SystemExit(f"not as expected: {line}")
            # 行っ is of 行く: 行う is written 行なっ in songs, or not at all.
            if f[4] == "記号" or f[0] in NOT_WORDS or (f[0], f[11]) == ("行っ", "オコナッ"):
                continue
            yield f
            for new, old in SPELLINGS.items():
                if f[10] == old:
                    end = next(n for n in range(len(old) + 1) if new.endswith(old[n:]))
                    yield [new[: len(new) - len(old) + end] + f[0][end:], *f[1:3], min(f[3], "5000", key=int), *f[4:]]


def words(tar):
    given = [(w, said, context, cost, "ending" if context == SUFFIX else "word") for w, said, context, cost in SONGS]
    best = {(w.encode(), context, JOINS.index(join)): (cost, said) for w, said, context, cost, join in given}
    all_words = list(rows(tar))
    # 聞けよ is 聞け and よ, not an order to be able to hear (聞ける).
    plain = {f[10] for f in all_words if f[8].startswith("五段")}
    can = {base + e + "る" for base, e in ((v[:-1], dict(zip("うくぐすつぬぶむる", "えけげせてねべめれ"))[v[-1]]) for v in plain)}
    for f in all_words:
        said, context, cost, join = reading(f), int(f[1]), int(f[3]), JOINS.index(joins(f))
        if not said or f[9] in ("命令ｙｏ", "未然ウ接続") and f[10] in can:
            continue
        # Of words that differ in nothing the analysis sees, the likeliest.
        key = (f[0].encode(), context, join)
        if key not in best or (cost, said) < best[key]:
            best[key] = (cost, said)
    return sorted((*k, *v) for k, v in best.items())


def matrix(tar, name):
    lines = io.TextIOWrapper(tar.extractfile(name), "ascii")
    n, m = map(int, next(lines).split())
    if n != m:
        raise SystemExit("the matrix is not square")
    costs = [0] * (n * n)
    for line in lines:
        before, after, cost = map(int, line.split())
        # By the later word first: the analysis asks for each word what may stand before it.
        costs[after * n + before] = cost
    return n, struct.pack(f"<{n * n}h", *costs)


def main():
    source = Path(sys.argv[1]).read_bytes()
    if hashlib.sha256(source).hexdigest() != SHA256:
        raise SystemExit("not the dictionary this was written for")
    tar = tarfile.open(fileobj=io.BytesIO(source))
    contexts, costs = matrix(tar, next(n for n in tar.getnames() if n.endswith("matrix.def")))
    rows = words(tar)
    shared, before = [], b""
    for w, *_ in rows:
        same = 0
        while same < min(len(w), len(before)) and w[same] == before[same]:
            same += 1
        shared.append(same)
        before = w
    n = len(rows)
    raw = b"".join([
        struct.pack("<II", contexts, n), costs,
        bytes(shared), bytes(len(r[0]) - s for r, s in zip(rows, shared)),
        struct.pack(f"<{n}H", *(r[1] for r in rows)), struct.pack(f"<{n}h", *(r[3] for r in rows)),
        bytes(r[2] for r in rows), bytes(len(r[4]) for r in rows),
        b"".join(r[0][s:] for r, s in zip(rows, shared)),
        b"".join(bytes(SIGNS.get(c, ord(c) - 0x30A0 & 0xFF) for c in r[4]) for r in rows),
    ])
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_bytes(gzip.compress(raw, 9, mtime=0))
    print(f"{n} words, {len(raw)} bytes, {OUT.stat().st_size} compressed")


if __name__ == "__main__":
    main()
