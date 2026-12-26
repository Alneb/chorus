// The app's player (docs/design/APP.md): the client core plays, keeps the queue and speaks for this
// device on Connect. The page sends it commands (`player` in apps/chorus) and draws the views it
// sends back; nothing here keeps state the core doesn't have.
import { Channel, invoke } from "@tauri-apps/api/core";
import { api, type Schemas } from "../api/client";
import { track as fetchTrack, type Track } from "../data";
import { live } from "../live.svelte";
import { notices } from "../notices.svelte";
import { offline } from "../offline.svelte";
import { prefs } from "../prefs.svelte";
import { aim, NO_PLACE, type Aimed } from "./aim";
import { begun } from "./latest";
import { Playhead } from "./playhead";
import { changeSound, readSound } from "./sound";
import { queueing } from "./queue";
import { Queued } from "./queued.svelte";
import type { Device, DeviceId, EntryId, Freshness, Player, QueueEntry, Shuffler, Source, TrackId } from "./types";
import { Wish } from "./wish.svelte";
import { chooseShuffler } from "./shuffler";

type Op = Schemas["QueueOp"];

/** What the core sends whenever its player or Connect changes. */
interface CoreView {
  /** Absent: the same as in the view before. */
  queue?: Schemas["QueueDto"];
  freshness: Freshness;
  /** The server can be reached, as far as the core knows. */
  connected: boolean;
  /** Why not. */
  trouble: string | null;
  /** A login page answers for the server. */
  login_page: boolean;
  playing: boolean;
  waiting: boolean;
  /** Where the song was when the view was sent. */
  position_ms: number;
  /** In percent. */
  speed: number;
  /** 0 to 100. */
  volume: number;
  devices: Device[];
  elsewhere: boolean;
  moving_to: string | null;
  /** What went wrong and still stands; each is said once. */
  problems: string[];
}

/** What the page asks of the core. */
type Ask =
  | { kind: "edit"; op: Op }
  | { kind: "toggle" }
  | { kind: "next" }
  | { kind: "previous" }
  | { kind: "seek"; ms: number }
  | { kind: "volume"; percent: number }
  | { kind: "transfer"; to: DeviceId }
  | { kind: "awake" };

/** How long "Checking what plays…" stands alone. */
const CHECKED_WITHIN = 1000;
/** An edit is on the screen within this, or it wasn't made. */
const SHOWN_WITHIN = 2000;

function seed(): number {
  const [a = 0, b = 0] = crypto.getRandomValues(new Uint32Array(2));
  return (a % 2 ** 21) * 2 ** 32 + b;
}

export class CorePlayer extends Queued implements Player {
  #view: CoreView | undefined = $state.raw();
  /** The song of `#at`, once its facts are here. */
  #song: Track | undefined = $state.raw();
  #at: Schemas["Entry"] | undefined;
  position = $state(0);
  #head = new Playhead();
  #turned = new Wish<boolean>();
  #loud = new Wish<number>();
  #ticker: ReturnType<typeof setInterval> | undefined;
  /** Who waits for the next queue the core sends. */
  readonly #shown: (() => void)[] = [];

  freshness = $derived(this.#view?.freshness ?? "checking");
  /** The server is taking its time to say what plays: the song from last time is shown meanwhile, under
      "Checking what plays…". Not at once, or yesterday's song flashes by on every start. */
  #late = $state(false);
  #lateness: ReturnType<typeof setTimeout> | undefined;
  track = $derived(this.freshness === "checking" && (this.#view?.elsewhere === true || !this.#late) ? undefined : this.#song);
  movingTo = $derived(this.#view?.moving_to ?? undefined);
  playing = $derived(this.#turned.over(this.#view?.playing ?? false));
  waiting = $derived(this.#view?.waiting ?? false);
  /** The app's own sound needs no browser's leave. */
  readonly wantsPress = false;
  pressed(): void {
    // Never asked.
  }
  buffered: number | undefined = undefined;
  drawn = (): Promise<number[] | null> => invoke<number[] | null>("drawn");
  duration = $derived(this.track?.duration_ms ?? 0);
  volume = $derived(this.#loud.over(this.#view?.volume ?? prefs.volume));
  stopsAfterSong = false;
  sound = readSound;
  setSound = changeSound;
  devices: readonly Device[] = $derived(this.#view?.devices ?? []);
  elsewhere = $derived(this.#view?.elsewhere ?? false);

  async start(): Promise<void> {
    // The core follows the queue and Connect itself; the page's live channel only spreads the
    // library's changes.
    const nothing = (): void => undefined;
    live.start({ queueChanged: nothing, command: nothing, shared: nothing, back: nothing, refused: nothing });
    offline.start();
    const views = new Channel<CoreView>();
    views.onmessage = (view) => {
      this.#take(view);
    };
    await invoke("player_views", { channel: views });
    // Turned off while this setting did nothing in the apps: carried over to the core, which keeps it from now on.
    if (!prefs.levelling) {
      await changeSound("level", 0);
      prefs.levelling = true;
    }
    // A phone's clocks and sockets sleep with it: the core makes sure of its connection.
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") this.#ask({ kind: "awake" });
    });
    // From Wi-Fi to mobile data the old connection is dead without a word.
    for (const change of ["online", "offline"]) window.addEventListener(change, () => { this.#ask({ kind: "awake" }); });
    const settings = await api.GET("/api/me/settings");
    this.shuffler = settings.data?.shuffle_algorithm ?? "spread";
  }

  play(from: Source, tracks: readonly TrackId[], at?: number, ms = 0): void {
    if (tracks.length === 0) return;
    begun();
    this.#ask({ kind: "edit", op: { op: "play_context", source: from, tracks: [...tracks], start: at ?? null, seed: seed() } });
    // Another device hears of the song later than of a place in it: there it begins at its start.
    if (ms > 0 && !this.elsewhere) this.#ask({ kind: "seek", ms });
  }

  /** A radio's songs from the first. It has its own order, from near to far, and never ends: shuffle and repeat go off. */
  radio(tracks: readonly TrackId[]): void {
    if (tracks.length === 0) return;
    begun();
    if (this.shuffled) this.#ask({ kind: "edit", op: { op: "set_shuffle", shuffle: null, seed: seed() } });
    if (this.repeat !== "off") this.#ask({ kind: "edit", op: { op: "set_repeat", repeat: "off" } });
    this.#ask({ kind: "edit", op: { op: "play_context", source: { kind: "mix" }, tracks: [...tracks], start: 0, seed: seed() } });
  }

  shuffle(from: Source, tracks: readonly TrackId[]): void {
    if (tracks.length === 0) return;
    begun();
    if (!this.shuffled) this.#ask({ kind: "edit", op: { op: "set_shuffle", shuffle: this.shuffler, seed: seed() } });
    this.#ask({ kind: "edit", op: { op: "play_context", source: from, tracks: [...tracks], start: null, seed: seed() } });
  }

  playNext(tracks: readonly TrackId[]): void {
    this.#ask({ kind: "edit", op: { op: "play_next", tracks: [...tracks] } }, this.joined(tracks, true));
  }

  enqueue(tracks: readonly TrackId[]): void {
    this.#ask({ kind: "edit", op: { op: "append", tracks: [...tracks] } }, this.joined(tracks, false));
  }

  fill(track: TrackId, beside: TrackId, after: boolean): boolean {
    const entry = this.entryOf(beside);
    if (entry === undefined) return false;
    this.#ask({ kind: "edit", op: { op: "fill", tracks: [track], beside: entry, after } });
    return true;
  }

  jump(entry: EntryId): void {
    this.#ask({ kind: "edit", op: { op: "jump", entry } });
  }

  protected change(ops: readonly Schemas["QueueOp"][]): void {
    for (const op of ops) this.#ask({ kind: "edit", op });
  }

  arrange(entries: readonly EntryId[], beside: EntryId, after: boolean, seen: readonly QueueEntry[] = [...this.queued, ...this.following]): Promise<void> {
    const { bring, put }: Aimed = this.queue === undefined ? {} : aim(this.queue, { entries, beside, after, seen });
    if (bring === undefined && put === undefined) {
      notices.say(NO_PLACE);
      return Promise.resolve();
    }
    // The core makes it at once; the view that has it comes a moment later.
    const shown = new Promise<void>((done) => {
      this.#shown.push(done);
      setTimeout(done, SHOWN_WITHIN);
    });
    for (const op of [bring, put]) if (op !== undefined) this.#ask({ kind: "edit", op });
    return shown;
  }

  intoQueue(entries: readonly EntryId[]): void {
    for (const op of queueing(entries, this.queued)) this.#ask({ kind: "edit", op });
  }

  toggle = (): void => {
    const on = !this.playing;
    this.#turned.make(on);
    this.#head.turned(on, performance.now());
    this.#tick(on);
    this.#ask({ kind: "toggle" });
  };

  next = (): void => {
    this.#ask({ kind: "next" });
  };

  previous = (): void => {
    if (this.position > 4000) this.seek(0);
    else this.#ask({ kind: "previous" });
  };

  seek(ms: number): void {
    const to = Math.round(Math.max(0, Math.min(ms, this.duration)));
    this.#head.went(to, performance.now());
    this.position = to;
    this.#ask({ kind: "seek", ms: to });
  }

  toggleShuffle = (): void => {
    this.#ask({ kind: "edit", op: { op: "set_shuffle", shuffle: this.shuffled ? null : this.shuffler, seed: seed() } });
  };

  setShuffler(how: Shuffler): void {
    notices.attempt(
      (async () => {
        await chooseShuffler(this, how);
        if (this.shuffled) this.#ask({ kind: "edit", op: { op: "set_shuffle", shuffle: how, seed: seed() } });
      })(),
    );
  }

  cycleRepeat = (): void => {
    const after = { off: "all", all: "one", one: "off" } as const;
    this.#ask({ kind: "edit", op: { op: "set_repeat", repeat: after[this.repeat] } });
  };

  setVolume(percent: number): void {
    if (!this.elsewhere) prefs.volume = percent;
    this.#loud.make(Math.round(percent));
    this.#ask({ kind: "volume", percent: Math.round(percent) });
  }

  transfer(to: DeviceId): void {
    this.#ask({ kind: "transfer", to });
  }

  #ask(ask: Ask, done?: Parameters<typeof notices.say>): void {
    notices.attempt(
      invoke("player", { ask }).then(() => {
        if (done !== undefined) notices.say(...done);
      }),
    );
  }

  #take(view: CoreView): void {
    const before = this.#view;
    this.#view = view;
    live.heard(view.connected, view.trouble, view.login_page);
    if (view.freshness !== "checking") {
      clearTimeout(this.#lateness);
      this.#lateness = undefined;
      this.#late = false;
    } else this.#lateness ??= setTimeout(() => { this.#late = true; }, CHECKED_WITHIN);
    if (view.queue !== undefined) {
      this.queue = view.queue;
      for (const done of this.#shown.splice(0)) done();
    }
    this.#turned.heard(view.playing);
    this.#loud.heard(view.volume);
    for (const p of view.problems) {
      if (before?.problems.includes(p) === true) continue;
      notices.say(p);
      // What was just asked may be what failed: show what is true.
      this.#turned.drop();
      this.#loud.drop();
    }
    const entry = this.queue?.entries.find((e) => e.id === this.queue?.current);
    if (entry?.id !== this.#at?.id || entry?.track !== this.#at?.track || (entry !== undefined && this.#song === undefined)) {
      if (entry?.id !== this.#at?.id) this.#head.reset();
      this.#at = entry;
      void this.#name(entry);
    }
    this.#head.said(view.position_ms, view.playing, performance.now(), view.speed);
    this.#show();
    this.#tick(view.playing);
  }

  /** The facts of the song now on; a slow answer about an earlier one is dropped. */
  async #name(entry: Schemas["Entry"] | undefined): Promise<void> {
    if (entry?.track === this.#song?.id) return;
    const song = entry === undefined ? undefined : await fetchTrack(entry.track).catch(() => undefined);
    if (this.#at === entry) this.#song = song;
  }

  /** The file of the song that is on came to the server: what is said of it is read again; the sound goes on. */
  async facts(): Promise<void> {
    const before = this.#song;
    if (before === undefined) return;
    const now = await fetchTrack(before.id, true);
    if (this.#song === before) this.#song = now;
  }

  #show(): void {
    this.position = Math.min(this.#head.at(performance.now()), this.duration || Infinity);
  }

  /** Between views the position moves on with the page's clock. */
  #tick(on: boolean): void {
    if (on === (this.#ticker !== undefined)) return;
    clearInterval(this.#ticker);
    this.#ticker = on
      ? setInterval(() => {
          this.#show();
        }, 250)
      : undefined;
  }
}
