// A song's words as their listener set them: what a version is called, and how far its lines were moved.
import type { Schemas } from "./api/client";

type Version = Pick<Schemas["LyricsDto"], "kind" | "source" | "language">;

const KINDS: Record<Version["kind"], string> = { original: "Original", translation: "Translation", romanised: "In Latin letters" };
const FROM: Record<Version["source"], string> = {
  file: "the file beside the song",
  embedded: "the song’s file",
  lrclib: "LRCLIB",
  musixmatch: "Musixmatch",
  bandcamp: "Bandcamp",
  genius: "Genius",
  netease: "NetEase",
  qq: "QQ Music",
  user: "you",
};

/** "Translation (es), from LRCLIB". */
export function versionName(v: Version): string {
  const language = v.language === null || v.language === undefined ? "" : ` (${v.language})`;
  return `${KINDS[v.kind]}${language}, from ${FROM[v.source]}`;
}

/** Lines of two versions as far apart as this are the same one. */
const SAME_LINE = 500;

/** Every line, and when it is heard. */
function heard(v: Pick<Schemas["LyricsDto"], "content" | "offset_ms">): { at: number | undefined; text: string }[] {
  if (v.content.type === "instrumental") return [];
  if (v.content.type === "plain") return v.content.lines.map((text) => ({ at: undefined, text }));
  return v.content.lines.map((l) => ({ at: l.at_ms - v.offset_ms, text: l.text }));
}

/** The lines of `shown` in Latin letters by the song's own romanised version, which goes before a reading the server
 *  makes; "" for a line that needs none. Nothing when there is no such version, or its lines aren't these. As
 *  `own_latin` in chorus-client-core. */
export function ownLatin(all: readonly Pick<Schemas["LyricsDto"], "kind" | "content" | "offset_ms">[], shown: Pick<Schemas["LyricsDto"], "kind" | "content" | "offset_ms">): string[] | undefined {
  if (shown.kind !== "original") return undefined;
  const lines = heard(shown);
  const said = (l: { text: string }): boolean => l.text.trim() !== "";
  const count = lines.filter(said).length;
  for (const v of all.filter((x) => x.kind === "romanised")) {
    const theirs = heard(v).filter(said);
    let turn = 0;
    const near = (at: number | undefined): string | undefined => {
      if (at === undefined) return undefined;
      const apart = (l: { at: number | undefined }): number => (l.at === undefined ? Infinity : Math.abs(l.at - at));
      const best = theirs.toSorted((a, b) => apart(a) - apart(b))[0];
      return best !== undefined && apart(best) <= SAME_LINE ? best.text : undefined;
    };
    const found = lines.map((l) => (!said(l) ? undefined : theirs.length === count ? theirs[turn++]?.text : near(l.at)));
    const matched = found.filter((t) => t !== undefined).length;
    if (matched > 0 && matched * 2 >= count) return found.map((t, i) => (t === undefined || t.trim() === lines[i]?.text.trim() ? "" : t));
  }
  return undefined;
}

/** `[mm:ss.xxx]` or, for a word, `<mm:ss.xxx>`. */
function stamp(ms: number, [open, close]: readonly [string, string]): string {
  const at = Math.max(0, ms);
  const two = (n: number): string => String(n).padStart(2, "0");
  return `${open}${two(Math.floor(at / 60_000))}:${two(Math.floor(at / 1000) % 60)}.${String(at % 1000).padStart(3, "0")}${close}`;
}

/** One line as it is written, and as it is read. */
interface Line {
  /** When it comes; nothing for a line that has no time yet. */
  at: number | undefined;
  /** What stands behind its time in the file: the text, or each word with a time of its own. */
  said: string;
  text: string;
}

/** The words as one writes them, and the times that go with them. */
export interface Draft {
  text: string;
  /** The lines the text was made from, while the times are out of sight. */
  lines: readonly Line[];
}

const LINE: readonly [string, string] = ["[", "]"];
const WORD: readonly [string, string] = ["<", ">"];

/** `[01:02.50]Words`, line by line; a line without a time has none. */
function read(timed: string): Line[] {
  return timed.split("\n").map((l) => {
    const m = /^\s*\[(\d+):(\d+(?:\.\d+)?)\](.*)$/.exec(l);
    const said = m?.[3] ?? l;
    const at = m === null ? undefined : Math.round((Number(m[1]) * 60 + Number(m[2])) * 1000);
    return { at, said, text: said.replace(/<\d+:[\d.]+>/g, "").trim() };
  });
}

/** A version to go on writing from, its times out of sight and timed as its listener hears it. */
export function draft(v: Pick<Schemas["LyricsDto"], "content" | "offset_ms" | "text"> | undefined): Draft {
  if (v === undefined || v.content.type === "instrumental") return { text: "", lines: [] };
  if (v.content.type === "plain") return { text: v.content.lines.join("\n"), lines: [] };
  // What somebody wrote themselves keeps its offset beside it.
  const by = typeof v.text === "string" ? 0 : v.offset_ms;
  const lines = v.content.lines.map((l) => {
    const words = l.words ?? [];
    const said = words.length === 0 ? l.text : words.map((w) => stamp(w.at_ms - by, WORD) + w.text).join("");
    return { at: Math.max(0, l.at_ms - by), said, text: l.text };
  });
  return { text: lines.map((l) => l.text).join("\n"), lines };
}

/** The same with its times shown. */
export const shownTimes = (d: Draft): string => timed(d.lines, d.text);
/** And out of sight again; nothing when no line has one. */
export function hiddenTimes(text: string): Draft {
  const lines = read(text);
  return lines.some((l) => l.at !== undefined) ? { text: lines.map((l) => l.text).join("\n"), lines } : { text, lines: [] };
}

/** Which old line each new one is: the longest run of lines that are the same, and between them line for line. */
function matched(old: readonly string[], now: readonly string[]): (number | undefined)[] {
  const runs = Array.from({ length: old.length + 1 }, () => new Array<number>(now.length + 1).fill(0));
  const run = (i: number, j: number): number => runs[i]?.[j] ?? 0;
  for (let i = old.length - 1; i >= 0; i--) {
    const row = runs[i];
    for (let j = now.length - 1; row !== undefined && j >= 0; j--) row[j] = old[i] === now[j] ? run(i + 1, j + 1) + 1 : Math.max(run(i + 1, j), run(i, j + 1));
  }
  const of = new Array<number | undefined>(now.length).fill(undefined);
  let [i, j, a, b] = [0, 0, 0, 0];
  const between = (): void => { while (a < i && b < j) of[b++] = a++; };
  while (i < old.length && j < now.length) {
    if (old[i] === now[j]) {
      between();
      of[j++] = i++;
      [a, b] = [i, j];
    } else if (run(i + 1, j) >= run(i, j + 1)) i++;
    else j++;
  }
  [i, j] = [old.length, now.length];
  between();
  return of;
}

/** A line after the last one with a time comes this much later. */
const APART = 3000;

/** The text with the times of the lines it was made from. A corrected line keeps its time; a new one comes between
 *  its neighbours. */
export function timed(lines: readonly Line[], text: string): string {
  if (!lines.some((l) => l.at !== undefined)) return text;
  const now = text.trimEnd().split("\n");
  const from = matched(lines.map((l) => l.text.trim()), now.map((l) => l.trim())).map((i) => (i === undefined ? undefined : lines[i]));
  const at = from.map((l) => l?.at);
  let before = 0;
  return now.map((said, k) => {
    let when = at[k];
    if (when === undefined) {
      const next = at.findIndex((t, n) => n > k && t !== undefined);
      const then = next < 0 ? undefined : at[next];
      when = then === undefined ? before + APART : Math.round(before + Math.max(0, then - before) / (next - k + 1));
    }
    before = when;
    const old = from[k];
    return stamp(when, LINE) + (old?.text.trim() === said.trim() ? old.said : said.trim());
  }).join("\n");
}

/** "0.5 s sooner"; positive offsets make the lines come sooner. */
export function moved(offset: number): string {
  if (offset === 0) return "As written";
  return `${String(Math.abs(offset) / 1000)} s ${offset > 0 ? "sooner" : "later"}`;
}
