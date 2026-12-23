/* eslint-disable svelte/prefer-svelte-reactivity -- the sets and maps are replaced, never changed */
// The names of the songs in the queue, which itself only has their ids: read as they are needed.
import { untrack } from "svelte";
import { track as fetchTrack, type Track } from "../data";
import { live } from "../live.svelte";
import type { QueueEntry } from "../player";

export class QueueNames {
  #known: ReadonlyMap<string, Track> = $state.raw(new Map());
  /** Songs whose names couldn't be read: not asked for again until somebody does, or the server is back. */
  #failed: ReadonlySet<string> = $state.raw(new Set());

  /** Called while a component starts. `wanted`: what it shows now. */
  constructor(wanted: () => readonly QueueEntry[]) {
    $effect(() => {
      if (live.connected) untrack(this.retry);
    });
    $effect(() => {
      const missing = [...new Set(wanted().map((e) => e.track))].filter((id) => !this.#known.has(id) && !this.#failed.has(id));
      if (missing.length === 0) return;
      let current = true;
      void Promise.all(missing.map((id) => fetchTrack(id).catch(() => undefined))).then((all) => {
        const got = all.flatMap((t, i) => (t === undefined ? [] : [[missing[i] ?? t.id, t] as const]));
        if (!current) return;
        if (got.length < all.length) this.#failed = new Set([...this.#failed, ...missing.filter((_, i) => all[i] === undefined)]);
        if (got.length > 0) this.#known = new Map([...this.#known, ...got]);
      });
      return () => {
        current = false;
      };
    });
  }

  retry = (): void => { this.#failed = new Set(); };

  of(e: QueueEntry): Track | undefined {
    return this.#known.get(e.track);
  }

  unread(e: QueueEntry): boolean {
    return this.#failed.has(e.track);
  }

  /** Those of these that are known. */
  all(some: readonly QueueEntry[]): Track[] {
    return some.flatMap((e) => this.of(e) ?? []);
  }

  /** Every one of these; what isn't known yet is read now. */
  async whole(some: readonly QueueEntry[]): Promise<Track[]> {
    return await Promise.all(some.map(async (e) => this.of(e) ?? (await fetchTrack(e.track))));
  }
}
