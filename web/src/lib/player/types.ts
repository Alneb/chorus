// What every screen knows of the player (WEB.md §2.2): commands in, a snapshot out. The browser's
// player is in browser.svelte.ts; the desktop and phone apps answer the same interface from the
// client core.
import type { SoundMenu } from "./sound";
import type { Schemas } from "../api/client";
import type { Track } from "../data";

export type TrackId = Schemas["TrackUid"];
export type QueueEntry = Schemas["Entry"];
export type EntryId = Schemas["EntryId"];
export type DeviceId = Schemas["EndpointId"];
export type Source = Schemas["ContextRef"];
export type Repeat = Schemas["Repeat"];
export type Shuffler = Schemas["Algorithm"];

/** Somewhere the music can play. */
export interface Device {
  readonly id: DeviceId;
  readonly name: string;
  /** This page or app itself. */
  readonly here: boolean;
  /** The one the controls act on. */
  readonly chosen: boolean;
  /** Its connection broke; it is waited for. */
  readonly reconnecting: boolean;
}

/** Whether the song shown is what is on now: `checking` while the server is asked (no song is shown
    then), `remembered` from the last time this device was in touch. */
export type Freshness = "checking" | "remembered" | "current";

/** What is true now. Implementations keep these reactive: reading one in a screen follows it. */
export interface Snapshot {
  readonly track: Track | undefined;
  /** Milliseconds into the song. */
  readonly position: number;
  readonly duration: number;
  readonly playing: boolean;
  /** The sound is late: still loading. */
  readonly waiting: boolean;
  /** Next or Previous was pressed, and the server has not answered yet. */
  readonly turning?: boolean;
  /** Music was sent here, and the browser plays nothing until somebody presses something on this page. */
  readonly wantsPress: boolean;
  /** How much of the song is buffered, 0–100; `undefined` when the platform can't say. */
  readonly buffered: number | undefined;
  /** The waveform of a stream the app reads past the server, as far as it is here; the server draws all else. */
  drawn?(): Promise<number[] | null>;
  readonly shuffled: boolean;
  /** How the user wants songs mixed. */
  readonly shuffler: Shuffler;
  readonly repeat: Repeat;
  /** What follows the current song: first what the user queued, then the rest of the list. */
  readonly queued: readonly QueueEntry[];
  readonly following: readonly QueueEntry[];
  /** With repeat on, what comes after the list's end: the list from its start, up to this song. */
  readonly again: readonly QueueEntry[];
  /** What played before this song, the last one last. */
  readonly played: readonly QueueEntry[];
  /** What the list was started from. */
  readonly source: Source | undefined;
  readonly devices: readonly Device[];
  /** Another device plays, so the controls steer that one. */
  readonly elsewhere: boolean;
  /** The device playback is on its way to. */
  readonly movingTo: string | undefined;
  readonly freshness: Freshness;
  /** 0 to 100. */
  readonly volume: number;
}

/** Commands never throw; what goes wrong is shown as a notice. */
export interface Player extends Snapshot {
  start: () => Promise<void>;
  /** Play a list from `at` (or wherever the shuffle begins), that song from `ms` on. */
  play: (from: Source, tracks: readonly TrackId[], at?: number, ms?: number) => void;
  shuffle: (from: Source, tracks: readonly TrackId[]) => void;
  /** A radio's songs, in their own order. */
  radio: (tracks: readonly TrackId[]) => void;
  playNext: (tracks: readonly TrackId[]) => void;
  enqueue: (tracks: readonly TrackId[]) => void;
  /** Put a song of the list that plays in its place there, beside another of its songs; what plays
      goes on. `false`: that other one isn't in the list (any more). */
  fill: (track: TrackId, beside: TrackId, after: boolean) => boolean;
  /** Play an entry now: one to come, or one of `played`. */
  jump: (entry: EntryId) => void;
  remove: (entries: readonly EntryId[]) => void;
  /** Put entries still to come right before or after another one, in the order given. `seen`: the list as it stands
      on the screen then, by which they find their place in a queue that changed meanwhile. Done once the queue has
      them there, or it was said why not. */
  arrange: (entries: readonly EntryId[], beside: EntryId, after: boolean, seen?: readonly QueueEntry[]) => Promise<void>;
  /** Put entries at the end of what the user queued. */
  intoQueue: (entries: readonly EntryId[]) => void;
  /** Forget what the user queued; the list that was playing goes on. */
  clearQueued: () => void;
  toggle: () => void;
  next: () => void;
  /** Back to the start of the song; to the one before when it has only just begun. */
  previous: () => void;
  seek: (ms: number) => void;
  toggleShuffle: () => void;
  setShuffler: (how: Shuffler) => void;
  cycleRepeat: () => void;
  setVolume: (percent: number) => void;
  /** How this device sounds: loudness, crossfade, equaliser. */
  sound: () => Promise<SoundMenu>;
  setSound: (kind: keyof SoundMenu, which: number) => Promise<SoundMenu>;
  /** The sleep timer waits for this song's end: the next one mustn't start over it. */
  stopsAfterSong: boolean;
  /** The answer to `wantsPress`: play it here, or leave it. */
  pressed: (play: boolean) => void;
  /** The file of the song that is on came to the server: what is said of it is read again; the sound goes on. */
  facts: () => Promise<void>;
  /** Hand the music to another device, or bring it here. */
  transfer: (to: DeviceId) => void;
}
