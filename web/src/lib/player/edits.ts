// The server's queue: read, and edited one edit at a time.
import { api, type Schemas } from "../api/client";
import { must, Refused } from "../data";
import { notices } from "../notices.svelte";
import { isLate } from "./queue";
import type { EntryId } from "./types";

export type Queue = Schemas["QueueDto"];
export type Op = Schemas["QueueOp"];

/** The browser plays nothing before a press on the page: `wantsPress` says so here, the message is for the other devices. */
export class WantsPress extends Error {}

/** An answer to an edit or about the queue comes within this, or not at all. */
const ANSWERS_WITHIN = 20_000;
/** Somebody else's edits can come first this often. */
const TRIES = 4;

/** 53 random bits: the most a JavaScript number carries exactly. */
export function seed(): number {
  const [a = 0, b = 0] = crypto.getRandomValues(new Uint32Array(2));
  return (a % 2 ** 21) * 2 ** 32 + b;
}

export async function readQueue(): Promise<Queue> {
  return must(await api.GET("/api/queue", { signal: AbortSignal.timeout(ANSWERS_WITHIN) }));
}

/** The queue that `plays` is from. Music can be handed on the moment it began, before the server has its queue: that is
    read again for three seconds. */
export async function queueOf(plays: EntryId | null | undefined, still: () => boolean): Promise<Queue> {
  let queue = await readQueue();
  for (let reads = 1; reads < 10 && still() && isLate(queue.entries, plays); reads++) {
    await new Promise((done) => setTimeout(done, 300));
    queue = await readQueue();
  }
  return queue;
}

/** The queue after `op`, made on `from` or on what is newer, for which it is asked again; without one the queue stays. `newer` is told of a queue somebody else edited first. */
export async function editQueue(from: Queue | undefined, op: Op | ((queue: Queue) => Op | undefined), play: boolean, newer: (queue: Queue) => void): Promise<Queue> {
  let queue = from ?? (await readQueue());
  for (let tries = 0; tries < TRIES; tries++) {
    const now = typeof op === "function" ? op(queue) : op;
    if (now === undefined) return queue;
    const answer = await api.POST("/api/queue", { body: { expect: queue.version, op: now, play }, signal: AbortSignal.timeout(ANSWERS_WITHIN) });
    if (answer.response.status !== 409) return must<Queue>(answer);
    // The same intent on the newer queue.
    queue = await readQueue();
    newer(queue);
  }
  throw new Refused("Another device keeps changing the queue. Try again.", 409);
}

/** What is asked for is done in its order; a failure is shown and doesn't stop the next one. */
export class InOrder {
  #last: Promise<unknown> = Promise.resolve();

  do(what: () => Promise<unknown>): void {
    const done = this.#last.then(what);
    this.#last = done.catch(() => undefined);
    notices.attempt(done.catch((e: unknown) => {
      if (!(e instanceof WantsPress)) throw e;
    }));
  }

  /** Once all that was asked so far is done. */
  async settled(): Promise<void> {
    await this.#last;
  }
}
