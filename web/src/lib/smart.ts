// A smart playlist's rules as its editor shows them: every rule is one row of plain fields, and becomes
// the server's rule once it is complete. Pure: tested with `node --test` (smart.test.ts).
import type { Schemas } from "./api/client";

export type Rules = Schemas["SmartRules"];
export type Rule = Schemas["Rule"];
export type About = Rule["about"];
export type How = Schemas["Text"];
export type Order = Schemas["SmartOrder"];

type Fields =
  | { as: "text" }
  /** From one number to another; either may stay empty. */
  | { as: "range"; most?: number }
  | { as: "either"; yes: string; no: string }
  /** The same, within some last days. */
  | { as: "days"; yes: string; no: string };

export const ABOUT: Record<About, { name: string } & Fields> = {
  artist: { name: "Artist", as: "text" },
  album: { name: "Album", as: "text" },
  title: { name: "Title", as: "text" },
  genre: { name: "Genre", as: "text" },
  composer: { name: "Composer", as: "text" },
  year: { name: "Year", as: "range" },
  loved: { name: "Love", as: "either", yes: "loved", no: "not loved" },
  stars: { name: "Your stars", as: "range", most: 5 },
  plays: { name: "Times you played it", as: "range" },
  heard: { name: "Last played", as: "days", yes: "in the last", no: "not in the last" },
  added: { name: "Came to chorus", as: "days", yes: "in the last", no: "not in the last" },
  minutes: { name: "Minutes long", as: "range" },
  owned: { name: "Where it is", as: "either", yes: "in the library", no: "only streamed" },
  lossless: { name: "Quality", as: "either", yes: "lossless", no: "not lossless" },
};

export const HOW: Record<How, string> = { is: "is", is_not: "is not", contains: "contains", contains_not: "does not contain" };

export const ORDERS: Record<Order, string> = {
  artist: "artist",
  title: "title",
  most_played: "most played",
  least_played: "least played",
  last_heard: "last played",
  longest_unheard: "longest not played",
  newest_added: "newest here",
  newest_year: "newest year",
  oldest_year: "oldest year",
  best_rated: "most stars",
  random: "random, new each day",
};

/** One row of the editor. Only the fields its `about` uses count. */
export interface Row {
  about: About;
  how: How;
  text: string;
  from: string;
  to: string;
  yes: boolean;
  days: string;
}

export const isAbout = (s: string): s is About => s in ABOUT;

export const blank = (about: About): Row => ({ about, how: "is", text: "", from: "", to: "", yes: true, days: "30" });

const shown = (n: number | null | undefined): string => (n === null || n === undefined ? "" : String(n));

export function rowOf(rule: Rule): Row {
  const row = blank(rule.about);
  if ("text" in rule) return { ...row, how: rule.how, text: rule.text };
  if ("within_days" in rule) return { ...row, yes: rule.yes, days: String(rule.within_days) };
  if ("yes" in rule) return { ...row, yes: rule.yes };
  return { ...row, from: shown(rule.from), to: shown(rule.to) };
}

/** A whole number typed; nothing for an empty field, `false` for anything else. */
function whole(s: string): number | null | false {
  const t = s.trim();
  if (t === "") return null;
  return /^\d{1,9}$/.test(t) ? Number(t) : false;
}

/** The rule a row says; nothing while it is not complete. */
export function ruleOf(row: Row): Rule | undefined {
  const { about, how, yes } = row;
  switch (about) {
    case "title":
    case "artist":
    case "album":
    case "genre":
    case "composer": {
      const text = row.text.trim();
      return text === "" ? undefined : { about, how, text };
    }
    case "loved":
    case "owned":
    case "lossless":
      return { about, yes };
    case "heard":
    case "added": {
      const within_days = whole(row.days);
      return within_days === null || within_days === false || within_days === 0 ? undefined : { about, within_days, yes };
    }
    case "year":
    case "stars":
    case "plays":
    case "minutes": {
      const from = whole(row.from);
      const to = whole(row.to);
      if (from === false || to === false || (from === null && to === null) || (from !== null && to !== null && from > to)) return undefined;
      const most = ABOUT[about].as === "range" ? ABOUT[about].most : undefined;
      if (most !== undefined && Math.max(from ?? 0, to ?? 0) > most) return undefined;
      return { about, from, to };
    }
  }
}

export interface Draft {
  meets: Rules["meets"];
  rows: readonly Row[];
  order: Order;
  limit: string;
}

export const draftOf = (r: Rules): Draft => ({ meets: r.meets ?? "all", rows: r.rules.map(rowOf), order: r.order ?? "artist", limit: shown(r.limit) });

/** The rules a draft says; nothing while a row or the limit is not complete. */
export function rulesOf(d: Draft): Rules | undefined {
  const rules = d.rows.map(ruleOf).filter((r) => r !== undefined);
  const limit = whole(d.limit);
  if (rules.length === 0 || rules.length < d.rows.length || limit === false || limit === 0) return undefined;
  return { meets: d.meets ?? "all", rules, order: d.order, limit };
}

/** What a new smart playlist starts with. */
export const FIRST: Rules = { meets: "all", rules: [{ about: "loved", yes: true }], order: "newest_added", limit: null };
