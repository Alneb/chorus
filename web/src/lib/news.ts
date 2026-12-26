// What a new version brings, told once in a small window (docs/design/NEWS.md). The words are in news.json, which the
// Android app reads too (apps/android/core/src/news.rs): the same rules stand in both.
import all from "./news.json" with { type: "json" };

export type Where = "browser" | "computer" | "phone";
interface Item {
  icon: string;
  title: string;
  text: string;
  /** Only for who may have files on the server, or only for who may not. */
  who?: string;
  /** Only in these apps. */
  on?: string[];
}
export interface News {
  version: string;
  title: string;
  lead: string;
  items: Item[];
}

/** The newest version there is something to say of. */
export const LATEST = all.at(-1)?.version ?? "";

/** What to tell somebody whose device last told of `seen`; the oldest is the welcome, for who has seen nothing. */
export function newsFor(seen: string | null, adds: boolean, on: Where, from: readonly News[] = all): News | undefined {
  const last = from.findIndex((n) => n.version === seen);
  const told = last < 0 ? from.slice(0, 1) : from.slice(last + 1);
  const newest = told.at(-1);
  const mine = (i: Item): boolean => (i.who === undefined || (i.who === "adds") === adds) && (i.on?.includes(on) ?? true);
  // The newest first: what came with a version that was skipped is still new.
  const items = told.toReversed().flatMap((n) => n.items.filter(mine));
  return newest === undefined || items.length === 0 ? undefined : { ...newest, items };
}
