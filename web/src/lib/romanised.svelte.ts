// Names and lyrics in other scripts, read in Latin letters. Asked once for each text, everything a
// page needs in one request.
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { untrack } from "svelte";
import { api } from "./api/client";
import { standing } from "./standing.svelte";

/** A letter that isn't Latin: only then is there anything to ask. */
const FOREIGN = /[^\P{L}\p{Script=Latin}\p{Script=Common}]/u;
/** What the server takes at once. */
const MOST = 500;

const known = new SvelteMap<string, string | undefined>();
const waiting = new SvelteSet<string>();

async function ask(): Promise<void> {
  const all = [...waiting];
  waiting.clear();
  for (let i = 0; i < all.length; i += MOST) {
    const texts = all.slice(i, i + MOST);
    const { data } = await api.POST("/api/romanise", { body: { texts } }).catch(() => ({ data: undefined }));
    // Offline, or an older server: no hint now, asked again the next time the text is shown.
    if (data === undefined) return;
    texts.forEach((t, k) => known.set(t, data.romanised[k] ?? undefined));
  }
}

/** Ask for these texts' readings; `romanised` shows them once they are here. */
export function learnRomanised(texts: readonly string[]): void {
  // Called from effects: what is known or asked already must not run them again.
  untrack(() => { learn(texts); });
}

function learn(texts: readonly string[]): void {
  // The server's readings know the library's own names of its artists: nothing for a guest.
  if (standing.guest) return;
  for (const t of texts) {
    if (!FOREIGN.test(t) || known.has(t) || waiting.has(t)) continue;
    if (waiting.size === 0) setTimeout(() => void ask(), 0);
    waiting.add(t);
  }
}

export const romanised = (text: string): string | undefined => known.get(text);
