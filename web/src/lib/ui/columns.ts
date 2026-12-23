// Which columns a list of songs has room for, and how wide each is.
export type Column = "cover" | "artist" | "album" | "year" | "format";

/** Under this a list is a phone's: no head, two lines to a song. */
const NARROW = 560;

export const isNarrow = (width: number): boolean => width > 0 && width < NARROW;

/** The first to go when it gets tight: a song's name comes before its year and its format. */
export function shownIn(width: number, columns: readonly Column[]): Column[] {
  const left: readonly Column[] = isNarrow(width) ? ["album", "year", "format"] : width < 680 ? ["year", "format"] : width < 760 ? ["year"] : [];
  return columns.filter((c) => !left.includes(c));
}

/** The grid's columns: number, cover, song, album, year, format, heart, length, menu, handle. */
export function template(has: (c: Column) => boolean, { narrow, grips }: { narrow: boolean; grips: boolean }): string {
  return [
    narrow && has("cover") ? "" : "36px",
    has("cover") ? "40px" : "",
    "minmax(0, 2.4fr)",
    has("album") ? "minmax(0, 1.6fr)" : "",
    has("year") ? "52px" : "",
    has("format") ? "128px" : "",
    "40px",
    narrow ? "" : "52px",
    "40px",
    grips ? "44px" : "",
  ].filter((c) => c !== "").join(" ");
}
