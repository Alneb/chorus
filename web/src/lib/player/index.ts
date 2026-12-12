// The player the screens use. The only place that knows which one it is.
import { BrowserPlayer } from "./browser.svelte";
import type { Player } from "./types";

export type { Device, EntryId, Player, QueueEntry, Repeat, Source } from "./types";
export const player: Player = new BrowserPlayer();
