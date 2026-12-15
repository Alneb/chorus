// What both players show of the queue they follow.
import type { Schemas } from "../api/client";
import { sections } from "./queue";
import type { Repeat, Shuffler } from "./types";

export abstract class Queued {
  protected queue: Schemas["QueueDto"] | undefined = $state.raw();
  readonly #cut = $derived(sections(this.queue));
  queued = $derived(this.#cut.queued);
  following = $derived(this.#cut.following);
  played = $derived(this.#cut.played);
  shuffled = $derived(this.#cut.shuffled);
  repeat: Repeat = $derived(this.#cut.repeat);
  shuffler: Shuffler = $state("spread");
}
