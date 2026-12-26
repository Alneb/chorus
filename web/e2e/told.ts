import { LATEST } from "../src/lib/news.ts";

/** A browser that was told what is new: the window over the page is a flow of its own. */
export function told(origin: string): { cookies: []; origins: { origin: string; localStorage: { name: string; value: string }[] }[] } {
  return { cookies: [], origins: [{ origin: new URL(origin).origin, localStorage: [{ name: "chorus.news", value: LATEST }] }] };
}
