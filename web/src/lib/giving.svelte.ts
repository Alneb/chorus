// An administrator puts songs into somebody else's library (docs/design/LIBRARIES.md): the server copies their files.
import { api, type Schemas } from "./api/client";
import { must, type Track } from "./data";
import { count } from "./format";
import { notices } from "./notices.svelte";
import { menu } from "./ui/menu.svelte";

type Library = Schemas["LibraryDto"];

class Giving {
  /** The server's libraries, for its administrators. */
  libraries: Library[] = $state.raw([]);

  get can(): boolean {
    return this.libraries.length > 1;
  }

  async load(): Promise<void> {
    this.libraries = must(await api.GET("/api/admin/libraries")).libraries;
  }

  /** Ask which library `tracks` go into, and put them there. */
  choose(e: MouseEvent, tracks: readonly Track[]): void {
    const put = async (l: Library): Promise<void> => {
      const { waiting } = must(await api.POST("/api/downloads", { body: { recordings: tracks.map((t) => t.recording), library: l.id } }));
      notices.say(waiting === 0 ? `${l.name} has them already.` : `${count(waiting, "song")} on the way into ${l.name}.`);
    };
    menu.open(e, this.libraries.map((l) => ({ label: l.name, act: () => { notices.attempt(put(l)); } })), `Put ${count(tracks.length, "song")} into`);
  }
}

export const giving = new Giving();
