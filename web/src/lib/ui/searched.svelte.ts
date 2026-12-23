// What this person searched for lately in this browser: only searches of which something was opened or played. Signing
// out forgets them, and whoever else signs in never sees them.
import type { Attachment } from "svelte/attachments";
import { remembered } from "../searched";
import { standing } from "../standing.svelte";
import { readStored, SEARCHED, writeStored } from "../stored";

class Searched {
  #kept = $state.raw(readStored(SEARCHED));
  readonly words = $derived.by((): string[] => {
    const { user, words } = this.#kept;
    return user === standing.user && Array.isArray(words) ? words.filter((w) => typeof w === "string") : [];
  });

  #keep(words: string[]): void {
    this.#kept = { user: standing.user, words };
    writeStored(SEARCHED, this.#kept);
  }

  forget(): void {
    this.#keep([]);
  }

  /** Put on what a search found: a press in it keeps the search. */
  from = (q: string): Attachment<HTMLElement> => (el) => {
    const press = (): void => { this.#keep(remembered(this.words, q)); };
    el.addEventListener("click", press, true);
    return () => { el.removeEventListener("click", press, true); };
  };
}

export const searched = new Searched();
