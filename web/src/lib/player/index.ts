// The player the screens use. The only place that knows which one it is.
import { inApp } from "../app";
import { BrowserPlayer } from "./browser.svelte";
import { CorePlayer } from "./core.svelte";
import type { Player } from "./types";

export type { Device, EntryId, Player, QueueEntry, Repeat, Shuffler, Source } from "./types";
export const player: Player = inApp ? new CorePlayer() : new BrowserPlayer();
