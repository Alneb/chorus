// What both players show of the queue they follow.
import type { Schemas } from "../api/client";
import { count } from "../format";
import { notices, type Offer } from "../notices.svelte";
import { restoring, sections } from "./queue";
import type { EntryId, Repeat, Shuffler, Source, TrackId } from "./types";

export abstract class Queued {
  protected queue: Schemas["QueueDto"] | undefined = $state.raw();
  readonly #cut = $derived(sections(this.queue));
  queued = $derived(this.#cut.queued);
  following = $derived(this.#cut.following);
  again = $derived(this.#cut.again);
  played = $derived(this.#cut.played);
  shuffled = $derived(this.#cut.shuffled);
  repeat: Repeat = $derived(this.#cut.repeat);
  /** What the list was started from. */
  readonly source: Source | undefined = $derived(this.queue?.state?.context?.source);
  /** The entry a song has in the list. */
  protected entryOf(track: TrackId): EntryId | undefined {
    return this.queue?.entries.find((e) => e.track === track)?.id;
  }
  shuffler: Shuffler = $state("spread");

  /** Make these edits, one after the other. */
  protected abstract change(ops: readonly Schemas["QueueOp"][]): void;

  /** What is said once songs joined the queue, and the way to take them out again. */
  protected joined(tracks: readonly TrackId[], next: boolean): [string, Offer] {
    const had = this.queued.map((e) => e.id);
    const what = tracks.length === 1 ? "" : `: ${count(tracks.length, "song")}`;
    return [
      `${next ? "Plays next" : "Added to the queue"}${what}`,
      {
        label: "Undo",
        act: () => {
          const entries = this.queued.filter((e) => !had.includes(e.id) && tracks.includes(e.track)).map((e) => e.id);
          if (entries.length > 0) this.change([{ op: "remove", entries }]);
          return Promise.resolve();
        },
      },
    ];
  }

  remove(entries: readonly EntryId[]): void {
    const was = { queued: this.queued, following: this.following };
    const n = [...was.queued, ...was.following].filter((e) => entries.includes(e.id)).length;
    if (n === 0) return;
    this.change([{ op: "remove", entries: [...entries] }]);
    notices.say(n === 1 ? "Removed from the queue" : `Removed ${count(n, "song")} from the queue`, {
      label: "Undo",
      act: () => {
        this.change(restoring(was, { queued: this.queued, following: this.following }, entries));
        return Promise.resolve();
      },
    });
  }

  clearQueued = (): void => {
    this.remove(this.queued.map((e) => e.id));
  };
}
