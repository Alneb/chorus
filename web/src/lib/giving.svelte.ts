// An administrator puts songs into somebody else's library (docs/design/LIBRARIES.md): the server copies their files,
// or moves them there, after saying what would go.
import { api, type Schemas } from "./api/client";
import { must, type Track } from "./data";
import { untilOver } from "./follow";
import { count } from "./format";
import { notices } from "./notices.svelte";
import { ask } from "./ui/ask.svelte";
import { menu } from "./ui/menu.svelte";

type Library = Schemas["LibraryDto"];
type Move = Schemas["MoveDto"];
type Of = Schemas["LibraryRef"];

const LOOK_AGAIN = 1000;

const read = async (id: string, state?: Schemas["ItemState"]): Promise<Schemas["MovePage"]> =>
  must(await api.GET("/api/moves/{id}", { params: { path: { id }, query: state === undefined ? {} : { state } } }));

/** Why the first file of `move` in this state stayed. */
const reason = async (move: Move, state: "refused" | "failed"): Promise<string> => (await read(move.id, state)).files[0]?.note ?? "the server doesn’t say why";

/** Until the server is done with it; what became of it. */
async function over(move: Move): Promise<Move> {
  let now = move;
  if (now.state === "running") await untilOver(async () => { now = (await read(move.id)).move; return now.state !== "running"; }, () => false, LOOK_AGAIN);
  return now;
}

async function undo(move: Move): Promise<void> {
  const back = await over(must(await api.POST("/api/moves/{id}/undo", { params: { path: { id: move.id } } })));
  notices.say(back.failed === 0 ? `${count(back.done, "file")} moved back.` : `${count(back.failed, "file")} couldn’t be moved back: ${await reason(back, "failed")}.`);
}

/** Move the files of `of` to `l`, once the person has seen how many go and which can't. */
async function move(l: Library, of: Of[]): Promise<void> {
  const plan = must(await api.POST("/api/moves", { body: { of, library: l.id } }));
  const stay = plan.refused === 0 ? "" : ` ${count(plan.refused, "file")} can’t be moved: ${await reason(plan, "refused")}.`;
  if (plan.planned === 0) {
    notices.say(stay === "" ? `${l.name} has them already.` : stay.trim());
    return;
  }
  const text = `Their files leave your library, with their lyrics and covers. You can put them back under Tidy up.${stay}`;
  if (!await ask.sure({ title: `Move ${count(plan.planned, "file")} to ${l.name}?`, text, action: "Move" })) return;
  const begun = must(await api.POST("/api/moves/{id}/apply", { params: { path: { id: plan.id } }, body: { plan_hash: plan.plan_hash } }));
  notices.say(`Moving to ${l.name}…`);
  const done = await over(begun);
  const left = done.failed === 0 ? "" : ` ${count(done.failed, "file")} stayed: ${await reason(done, "failed")}.`;
  notices.say(`${count(done.done, "file")} moved to ${l.name}.${left}`, done.done === 0 ? undefined : { label: "Undo", act: () => undo(done) });
}

class Giving {
  /** The server's libraries, for its administrators. */
  libraries: Library[] = $state.raw([]);

  get can(): boolean {
    return this.libraries.length > 1;
  }

  async load(): Promise<void> {
    this.libraries = must(await api.GET("/api/admin/libraries")).libraries;
  }

  /** Ask which library `tracks` go into and whether they stay here too, and put them there. `whole`: what to move
   *  when that is more than these songs, as an album with its cover. */
  choose(e: MouseEvent, tracks: readonly Track[], whole?: Of): void {
    const put = async (l: Library): Promise<void> => {
      const { waiting } = must(await api.POST("/api/downloads", { body: { recordings: tracks.map((t) => t.recording), library: l.id } }));
      notices.say(waiting === 0 ? `${l.name} has them already.` : `${count(waiting, "song")} on the way into ${l.name}.`);
    };
    const of = whole === undefined ? [...new Set(tracks.map((t) => t.recording))].map((id): Of => ({ kind: "recording", id })) : [whole];
    const how = (l: Library) => (): void => {
      menu.open(e, [
        { label: "Copy", note: "They stay in your library too", act: () => { notices.attempt(put(l)); } },
        { label: "Move", note: "They leave your library", act: () => { notices.attempt(move(l, of), "Looking at the files…"); } },
      ], `Into ${l.name}`);
    };
    menu.open(e, this.libraries.map((l) => ({ label: l.name, act: how(l) })), `Put ${count(tracks.length, "song")} into`);
  }
}

export const giving = new Giving();
