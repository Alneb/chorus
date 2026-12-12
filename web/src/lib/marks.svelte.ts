// Loved songs, shown at once and corrected by the server's answer.
import { SvelteSet } from "svelte/reactivity";
import { api, type Schemas } from "./api/client";
import { must, mustBeDone } from "./data";
import { notices } from "./notices.svelte";

type Recording = Schemas["RecordingUid"];

class Marks {
  loved = new SvelteSet<Recording>();

  async load(): Promise<void> {
    const likes = must(await api.GET("/api/likes", { params: { query: { limit: 10_000 } } }));
    this.loved.clear();
    for (const l of likes) {
      if (l.feeling === "love" && l.recording !== null && l.recording !== undefined) this.loved.add(l.recording);
    }
  }

  toggle(recording: Recording): void {
    const was = this.loved.has(recording);
    this.#set(recording, !was);
    notices.attempt(
      this.#send(recording, !was).catch((e: unknown) => {
        this.#set(recording, was);
        throw e;
      }),
    );
  }

  #set(recording: Recording, loved: boolean): void {
    if (loved) this.loved.add(recording);
    else this.loved.delete(recording);
  }

  async #send(recording: Recording, loved: boolean): Promise<void> {
    const params = { path: { recording } };
    mustBeDone(
      loved
        ? await api.PUT("/api/likes/{recording}", { params, body: { feeling: "love" } })
        : await api.DELETE("/api/likes/{recording}", { params }),
    );
  }
}

export const marks = new Marks();
