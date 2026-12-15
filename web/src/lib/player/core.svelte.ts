// The app's player (docs/design/APP.md): the client core plays, keeps the queue and speaks for this
// device on Connect. The page sends it commands (`player` in apps/chorus) and draws the views it
// sends back; nothing here keeps state the core doesn't have.
import { Channel, invoke } from "@tauri-apps/api/core";
import { api, type Schemas } from "../api/client";
import { must, track as fetchTrack, type Track } from "../data";
import { live } from "../live.svelte";
import { notices } from "../notices.svelte";
import { offline } from "../offline.svelte";
import { prefs } from "../prefs.svelte";
import { sections } from "./queue";
import type { Device, DeviceId, EntryId, Player, Repeat, Shuffler, Source, TrackId } from "./types";

type Op = Schemas["QueueOp"];

/** What the core sends whenever its player or Connect changes. */
interface CoreView {
  queue: Schemas["QueueDto"];
  playing: boolean;
  waiting: boolean;
  /** Where the song was when the view was sent. */
  position_ms: number;
  /** 0 to 100. */
  volume: number;
  devices: Device[];
  elsewhere: boolean;
  /** The core's last problem, shown once. */
  error: string | null;
}

/** What the page asks of the core. */
type Ask =
  | { kind: "edit"; op: Op }
  | { kind: "toggle" }
  | { kind: "next" }
  | { kind: "previous" }
  | { kind: "seek"; ms: number }
  | { kind: "volume"; percent: number }
  | { kind: "transfer"; to: DeviceId };

function seed(): number {
  const [a = 0, b = 0] = crypto.getRandomValues(new Uint32Array(2));
  return (a % 2 ** 21) * 2 ** 32 + b;
}

export class CorePlayer implements Player {
  #view: CoreView | undefined = $state.raw();
  track: Track | undefined = $state.raw();
  position = $state(0);
  #lastError: string | null = null;
  #ticker: ReturnType<typeof setInterval> | undefined;

  playing = $derived(this.#view?.playing ?? false);
  waiting = $derived(this.#view?.waiting ?? false);
  buffered: number | undefined = undefined;
  shuffled = $derived((this.#view?.queue.state?.shuffle ?? null) !== null);
  shuffler: Shuffler = $state("spread");
  repeat: Repeat = $derived(this.#view?.queue.repeat ?? "off");
  duration = $derived(this.track?.duration_ms ?? 0);
  volume = $derived(this.#view?.volume ?? prefs.volume);
  levelling = $derived(prefs.levelling);
  devices: readonly Device[] = $derived(this.#view?.devices ?? []);
  elsewhere = $derived(this.#view?.elsewhere ?? false);
  #ahead = $derived(sections(this.#view?.queue));
  queued = $derived(this.#ahead.queued);
  following = $derived(this.#ahead.following);

  async start(): Promise<void> {
    // The core follows the queue and Connect itself; the page's live channel only spreads the
    // library's changes.
    live.start({ queueChanged: () => undefined, command: () => undefined, shared: () => undefined });
    offline.start();
    const views = new Channel<CoreView>();
    views.onmessage = (view) => {
      void this.#take(view);
    };
    await invoke("player_views", { channel: views });
    const settings = await api.GET("/api/me/settings");
    this.shuffler = settings.data?.shuffle_algorithm ?? "spread";
  }

  play(from: Source, tracks: readonly TrackId[], at?: number): void {
    if (tracks.length === 0) return;
    this.#ask({ kind: "edit", op: { op: "play_context", source: from, tracks: [...tracks], start: at ?? null, seed: seed() } });
  }

  shuffle(from: Source, tracks: readonly TrackId[]): void {
    if (tracks.length === 0) return;
    if (!this.shuffled) this.#ask({ kind: "edit", op: { op: "set_shuffle", shuffle: this.shuffler, seed: seed() } });
    this.#ask({ kind: "edit", op: { op: "play_context", source: from, tracks: [...tracks], start: null, seed: seed() } });
  }

  playNext(tracks: readonly TrackId[]): void {
    this.#ask({ kind: "edit", op: { op: "play_next", tracks: [...tracks] } }, "Plays next");
  }

  enqueue(tracks: readonly TrackId[]): void {
    this.#ask({ kind: "edit", op: { op: "append", tracks: [...tracks] } }, "Added to the queue");
  }

  jump(entry: EntryId): void {
    this.#ask({ kind: "edit", op: { op: "jump", entry } });
  }

  remove(entry: EntryId): void {
    this.#ask({ kind: "edit", op: { op: "remove", entries: [entry] } });
  }

  move(entry: EntryId, before?: EntryId): void {
    this.#ask({ kind: "edit", op: { op: "move", entry, before: before ?? null } });
  }

  clearQueued = (): void => {
    this.#ask({ kind: "edit", op: { op: "clear_user_queue" } });
  };

  toggle = (): void => {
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
    this.position = to;
    this.#ask({ kind: "seek", ms: to });
  }

  toggleShuffle = (): void => {
    this.#ask({ kind: "edit", op: { op: "set_shuffle", shuffle: this.shuffled ? null : this.shuffler, seed: seed() } });
  };

  setShuffler(how: Shuffler): void {
    this.shuffler = how;
    notices.attempt(
      (async () => {
        must(await api.PATCH("/api/me/settings", { body: { shuffle_algorithm: how } }));
        if (this.shuffled) this.#ask({ kind: "edit", op: { op: "set_shuffle", shuffle: how, seed: seed() } });
      })(),
    );
  }

  cycleRepeat = (): void => {
    const after = { off: "all", all: "one", one: "off" } as const;
    this.#ask({ kind: "edit", op: { op: "set_repeat", repeat: after[this.repeat] } });
  };

  setVolume(percent: number): void {
    prefs.volume = percent;
    this.#ask({ kind: "volume", percent: Math.round(percent) });
  }

  setLevelling(on: boolean): void {
    // The core levels by the server's loudness values on its own; the choice is kept for later.
    prefs.levelling = on;
  }

  transfer(to: DeviceId): void {
    this.#ask({ kind: "transfer", to });
  }

  #ask(ask: Ask, done?: string): void {
    notices.attempt(
      invoke("player", { ask }).then(() => {
        if (done !== undefined) notices.say(done);
      }),
    );
  }

  async #take(view: CoreView): Promise<void> {
    const before = this.#view?.queue.entries.find((e) => e.id === this.#view?.queue.current)?.track;
    this.#view = view;
    this.position = view.position_ms;
    if (view.error !== null && view.error !== this.#lastError) notices.say(view.error);
    this.#lastError = view.error;
    this.#tick(view.playing);
    const now = view.queue.entries.find((e) => e.id === view.queue.current)?.track;
    if (now === undefined) this.track = undefined;
    else if (now !== before || this.track === undefined) this.track = await fetchTrack(now).catch(() => undefined);
  }

  /** Between views the position moves on with the page's clock. */
  #tick(on: boolean): void {
    clearInterval(this.#ticker);
    this.#ticker = undefined;
    if (!on) return;
    let last = performance.now();
    this.#ticker = setInterval(() => {
      const now = performance.now();
      this.position = Math.min(this.position + (now - last), this.duration || Infinity);
      last = now;
    }, 250);
  }
}
