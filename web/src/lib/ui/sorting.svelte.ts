// Every list's order, chosen with one control (SortBy.svelte) and remembered in this browser (owner,
// 2026-12-14, item 12: "every list must be sortable"), by the rules of sortMemory.ts. Sorting a playlist
// is a way of looking at it: its own order is only rewritten by moving songs.
import { api } from "../api/client";
import { must, type Playlist, type Track } from "../data";
import { pinnedFirst } from "../playlists";
import type { Listed } from "../found";
import { marks } from "../marks.svelte";
import { notices } from "../notices.svelte";
import { learnRomanised, romanised } from "../romanised.svelte";
import { chosen, isUsual, withChoice, type Kept, type SortPlace } from "../sortMemory";
import { readStored, writeStored } from "../stored";
import { arranged, trackKeys, type Choice, type Keys } from "../view";

const KEY = "chorus.sorts";

/** How often one played each song, read when a list is first sorted by it. */
class Plays {
  #of: ReadonlyMap<string, number> = $state.raw(new Map());
  #asked = false;

  get = (recording: string): number | null => this.#of.get(recording) ?? null;

  want(): void {
    if (this.#asked) return;
    this.#asked = true;
    notices.attempt(this.#read());
  }

  async #read(): Promise<void> {
    this.#of = new Map(must(await api.GET("/api/listens/counts")).map((s) => [s.recording, s.plays] as const));
  }
}

const plays = new Plays();

/** What a song can be sorted by, one's own plays and stars too. */
export const songKeys = (t: Track): Keys => ({
  ...trackKeys(t),
  plays: plays.get(t.recording),
  rating: marks.stars({ kind: "recording", id: t.recording }) ?? null,
});

/** The same of a song of an album's full list, which may not be here. */
export const listedKeys = (t: Listed): Keys =>
  t.play.kind === "ours" ? songKeys(t.play.track) : { title: t.title, artist: t.artists.join(", "), length: t.duration_ms ?? null };

/** The same of a playlist, for its page and the side bar. */
export const playlistKeys = (p: Playlist): Keys => ({ title: p.name, owner: p.owner, songs: p.entries, added: p.last_added_at, made: p.created_at });

class Sorts {
  #all: Kept = $state.raw(readStored(KEY));

  of(at: SortPlace): Choice {
    return chosen(this.#all, at);
  }

  set(at: SortPlace, c: Choice): void {
    this.#all = withChoice(this.#all, at, c);
    writeStored(KEY, this.#all);
  }

  usual(at: SortPlace): boolean {
    return isUsual(this.#all, at);
  }

  /** These rows in the list's order. */
  arrange<T>(at: SortPlace, rows: readonly T[], keys: (row: T) => Keys): T[] {
    const choice = this.of(at);
    if (choice.by === "plays") queueMicrotask(() => { plays.want(); });
    const by = choice.by;
    const names = by === "own" ? [] : rows.map((r) => keys(r)[by]).filter((v) => typeof v === "string");
    // They move to their place once their readings are here.
    if (names.length > 0) queueMicrotask(() => { learnRomanised(names); });
    return arranged(rows, keys, choice, romanised);
  }
}

export const sorts = new Sorts();

/** Playlists in the order chosen for them, the pinned ones before all others. */
export function playlistsInOrder(lists: readonly Playlist[]): Playlist[] {
  return pinnedFirst(sorts.arrange("playlists", lists, playlistKeys));
}
