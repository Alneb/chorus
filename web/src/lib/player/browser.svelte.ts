// The browser's player [G-338]. The server's queue is the only queue: every action is an edit of
// it, and what plays follows the answer. One device plays at a time (CONNECT.md): starting a song
// here takes over; the plain controls steer whichever device is playing.
import { api, type Schemas } from "../api/client";
import { must, Refused, track as fetchTrack, type Track } from "../data";
import { live, type Order, type Shared } from "../live.svelte";
import { notices } from "../notices.svelte";
import { prefs } from "../prefs.svelte";
import { Deck, levelled, source } from "./deck";
import { waitsAfter } from "./loading";
import { PlayLog } from "./plays";
import { failureReason } from "../streaming.svelte";
import { sections } from "./queue";
import type { Device, DeviceId, EntryId, Player, Repeat, Shuffler, Source, TrackId } from "./types";

type Queue = Schemas["QueueDto"];
type Op = Schemas["QueueOp"];

/** 53 random bits: the most a JavaScript number carries exactly. */
function seed(): number {
  const [a = 0, b = 0] = crypto.getRandomValues(new Uint32Array(2));
  return (a % 2 ** 21) * 2 ** 32 + b;
}

const REPORT_EVERY = 10_000;
const PREPARE_BEFORE = 25_000;

export class BrowserPlayer implements Player {
  #queue: Queue | undefined = $state.raw();
  track: Track | undefined = $state.raw();
  position = $state(0);
  #sounding = $state(false);
  waiting = $state(false);
  buffered = $state<number | undefined>(undefined);
  #shared: Shared | undefined = $state.raw();

  /** Another device is the player, so the controls steer it. */
  elsewhere = $derived(
    this.#shared?.active !== null && this.#shared?.active !== undefined && this.#shared.active !== live.me,
  );
  devices: Device[] = $derived(
    live.endpoints
      .filter((e) => e.can_play)
      .map((e) => {
        const here = e.id === live.me;
        const chosen = this.elsewhere ? e.id === this.#shared?.active : here;
        return { id: e.id, name: here ? "This browser" : e.name, here, chosen };
      }),
  );
  playing = $derived(this.elsewhere ? (this.#shared?.playing ?? false) : this.#sounding);
  shuffled = $derived((this.#queue?.state?.shuffle ?? null) !== null);
  shuffler: Shuffler = $state("spread");
  repeat: Repeat = $derived(this.#queue?.repeat ?? "off");
  duration = $derived(this.track?.duration_ms ?? 0);
  volume = $derived(prefs.volume);
  levelling = $derived(prefs.levelling);

  #ahead = $derived(sections(this.#queue));
  queued = $derived(this.#ahead.queued);
  following = $derived(this.#ahead.following);
  #after = $derived(this.queued[0] ?? this.following[0]);

  #deck = new Deck({
    moved: (ms) => {
      this.#moved(ms);
    },
    playing: (on) => {
      this.#turned(on);
    },
    waiting: (on) => {
      this.waiting = waitsAfter(on ? "stalled" : "sounds");
    },
    buffered: (percent) => {
      this.buffered = percent;
    },
    ended: () => {
      void this.#finished();
    },
    failed: () => {
      void this.#broke();
    },
  });
  #log = new PlayLog();
  /** The entry on the deck, and whether its play was begun in the log. */
  #loaded: number | undefined;
  #begun = false;
  #retried = false;
  #reported = 0;
  #edits: Promise<unknown> = Promise.resolve();
  #ticker: ReturnType<typeof setInterval> | undefined;

  async start(): Promise<void> {
    live.start({
      queueChanged: () => {
        void this.#refresh().catch(() => undefined);
      },
      command: (order) => {
        void this.#obey(order);
      },
      shared: (view) => {
        this.#share(view);
      },
    });
    this.#mediaKeys();
    window.addEventListener("pagehide", () => {
      if (this.#begun && !this.#deck.paused) this.#log.note({ kind: "paused", at: this.#at() });
    });
    void this.#log.flush();
    const settings = await api.GET("/api/me/settings");
    this.shuffler = settings.data?.shuffle_algorithm ?? "spread";
    await this.#refresh(true);
  }

  // --- What the user asks for ------------------------------------------------------------------

  play(from: Source, tracks: readonly TrackId[], at?: number): void {
    if (tracks.length === 0) return;
    this.#do(async () => {
      await this.#edit({ op: "play_context", source: from, tracks: [...tracks], start: at ?? null, seed: seed() });
      await this.#playHere(0);
    });
  }

  shuffle(from: Source, tracks: readonly TrackId[]): void {
    if (tracks.length === 0) return;
    this.#do(async () => {
      if (!this.shuffled) await this.#edit({ op: "set_shuffle", shuffle: this.shuffler, seed: seed() });
      await this.#edit({ op: "play_context", source: from, tracks: [...tracks], start: null, seed: seed() });
      await this.#playHere(0);
    });
  }

  playNext(tracks: readonly TrackId[]): void {
    this.#do(async () => {
      await this.#edit({ op: "play_next", tracks: [...tracks] });
      notices.say("Plays next");
    });
  }

  enqueue(tracks: readonly TrackId[]): void {
    this.#do(async () => {
      await this.#edit({ op: "append", tracks: [...tracks] });
      notices.say("Added to the queue");
    });
  }

  jump(entry: EntryId): void {
    this.#do(async () => {
      this.#leave("skipped");
      await this.#edit({ op: "jump", entry: entry });
      await this.#playHere(0);
    });
  }

  remove(entry: EntryId): void {
    this.#do(() => this.#edit({ op: "remove", entries: [entry] }));
  }

  move(entry: EntryId, before?: EntryId): void {
    this.#do(() => this.#edit({ op: "move", entry, before: before ?? null }));
  }

  clearQueued = (): void => {
    this.#do(() => this.#edit({ op: "clear_user_queue" }));
  };

  toggle = (): void => {
    if (this.elsewhere) {
      live.send({ type: "command", command: { kind: this.playing ? "pause" : "play" } });
      return;
    }
    if (this.#sounding) this.#deck.pause();
    else this.#do(() => this.#playHere());
  };

  next = (): void => {
    if (this.elsewhere) {
      live.send({ type: "command", command: { kind: "next" } });
      return;
    }
    this.#do(() => this.#step("advance"));
  };

  previous = (): void => {
    if (this.elsewhere) {
      live.send({ type: "command", command: { kind: "previous" } });
      return;
    }
    if (this.position > 4000) this.seek(0);
    else this.#do(() => this.#step("previous"));
  };

  seek(ms: number): void {
    const to = Math.round(Math.max(0, Math.min(ms, this.duration)));
    if (this.elsewhere) {
      live.send({ type: "command", command: { kind: "seek", position_ms: to } });
      return;
    }
    if (this.#begun) this.#log.note({ kind: "seeked", from: this.#at(), to });
    this.#deck.seek(to);
    this.position = to;
    this.#report();
  }

  toggleShuffle = (): void => {
    this.#do(() => this.#edit({ op: "set_shuffle", shuffle: this.shuffled ? null : this.shuffler, seed: seed() }));
  };

  setShuffler(how: Shuffler): void {
    this.shuffler = how;
    this.#do(async () => {
      must(await api.PATCH("/api/me/settings", { body: { shuffle_algorithm: how } }));
      if (this.shuffled) await this.#edit({ op: "set_shuffle", shuffle: how, seed: seed() });
    });
  }

  cycleRepeat = (): void => {
    const after = { off: "all", all: "one", one: "off" } as const;
    this.#do(() => this.#edit({ op: "set_repeat", repeat: after[this.repeat] }));
  };

  setVolume(percent: number): void {
    prefs.volume = percent;
    if (this.elsewhere) live.send({ type: "command", command: { kind: "volume", percent: Math.round(percent) } });
    else this.#level();
  }

  transfer(to: DeviceId): void {
    if (to === live.me) {
      this.#do(() => this.#playHere(this.position));
      return;
    }
    live.send({ type: "transfer", to, play: this.playing });
  }

  setLevelling(on: boolean): void {
    prefs.levelling = on;
    this.#level();
  }

  // --- The queue -------------------------------------------------------------------------------

  /** One edit at a time, in order; a failure is shown and doesn't stop the next one. */
  #do(what: () => Promise<unknown>): void {
    const done = this.#edits.then(what);
    this.#edits = done.catch(() => undefined);
    notices.attempt(done);
  }

  async #edit(op: Op): Promise<void> {
    for (let tries = 0; tries < 4; tries++) {
      const expect = this.#queue?.version ?? (await this.#read()).version;
      const answer = await api.POST("/api/queue", { body: { expect, op } });
      if (answer.response.status === 409) {
        // Someone edited first: the same intent on the newer queue.
        this.#queue = await this.#read();
        continue;
      }
      this.#queue = must<Queue>(answer);
      return;
    }
    throw new Refused("Another device keeps changing the queue. Try again.", 409);
  }

  async #read(): Promise<Queue> {
    return must(await api.GET("/api/queue"));
  }

  async #refresh(resume = false): Promise<void> {
    const before = this.#queue?.version;
    const queue = await this.#read();
    if (queue.version === before) return;
    this.#queue = queue;
    if (this.#sounding && this.#loaded !== queue.current) await this.#playHere(0);
    else await this.#show(resume || this.#loaded !== queue.current ? queue.position_ms : undefined);
  }

  /** The current song's facts on screen; nothing starts. */
  async #show(position?: number): Promise<void> {
    const current = this.#current();
    if (current === undefined) {
      this.track = undefined;
      this.position = 0;
      return;
    }
    this.track = await fetchTrack(current.track);
    if (position !== undefined && !this.elsewhere) this.position = position;
  }

  #current(): Schemas["Entry"] | undefined {
    const q = this.#queue;
    return q?.entries.find((e) => e.id === q.current);
  }

  // --- The sound -------------------------------------------------------------------------------

  /** Make the sound follow the queue's current entry, from `position` or where it stands. */
  async #playHere(position?: number): Promise<void> {
    const current = this.#current();
    if (current === undefined) {
      this.#silence();
      return;
    }
    if (this.#loaded !== current.id || position !== undefined) {
      const track = await fetchTrack(current.track);
      const url = source(track);
      this.track = track;
      if (url === undefined) throw new Refused(`“${track.title}” has no file or stream to play.`, 404);
      const at = position ?? this.position;
      if (this.#begun) this.#leave("skipped");
      this.#loaded = current.id;
      this.#retried = false;
      this.position = at;
      this.waiting = waitsAfter("put");
      this.buffered = undefined;
      this.#level();
      this.#deck.put(url, at);
    }
    // Claimed before the sound starts: the server tells the other device to stop.
    this.#shared = undefined;
    await this.#sound();
  }

  async #sound(): Promise<void> {
    try {
      await this.#deck.play();
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") return;
      if (e instanceof DOMException && e.name === "NotAllowedError") {
        this.waiting = waitsAfter("refused");
        throw new Refused("The browser wants a click before it plays sound. Press play.", 403);
      }
      // The element's own error event deals with the rest.
    }
  }

  #silence(): void {
    this.#deck.stop();
    this.#loaded = undefined;
    this.#begun = false;
    this.#sounding = false;
    this.waiting = waitsAfter("silent");
    this.buffered = undefined;
    this.track = undefined;
    this.position = 0;
  }

  async #step(op: "advance" | "previous"): Promise<void> {
    const from = this.#queue?.current ?? null;
    this.#leave("skipped");
    await this.#edit({ op, from });
    await this.#playHere(0);
  }

  #leave(reason: Schemas["EndReason"]): void {
    if (this.#begun) this.#log.note({ kind: "ended", at: this.#at(), reason });
    this.#begun = false;
  }

  async #finished(): Promise<void> {
    this.position = this.duration;
    this.#leave("completed");
    if (this.repeat === "one") {
      this.#do(() => this.#playHere(0));
      return;
    }
    this.#do(async () => {
      await this.#edit({ op: "advance", from: this.#queue?.current ?? null });
      await this.#playHere(0);
      if (this.#current() === undefined) this.#report();
    });
    await this.#edits;
  }

  /** A stream that failed is tried once with a fresh URL, then skipped with a word about it. */
  async #broke(): Promise<void> {
    const track = this.track;
    if (track === undefined) return;
    if (!this.#retried) {
      this.#retried = true;
      const fresh = await fetchTrack(track.id, true).catch(() => undefined);
      const url = fresh === undefined ? undefined : source(fresh);
      if (url !== undefined) {
        this.waiting = waitsAfter("put");
        this.#deck.put(url, this.position);
        await this.#sound().catch(() => undefined);
        return;
      }
    }
    const why = await failureReason(track.id);
    notices.say(why === undefined ? `“${track.title}” could not be played.` : `“${track.title}” could not be played: ${why}`);
    this.#leave("error");
    this.#sounding = false;
    this.waiting = waitsAfter("silent");
    this.#report();
  }

  #turned(on: boolean): void {
    this.#sounding = on;
    // Played again before it loaded, the element says itself that it waits.
    if (!on) this.waiting = waitsAfter("paused");
    if (on && !this.#begun && this.track !== undefined) {
      this.#log.begin(this.track.id, this.#at());
      this.#begun = true;
    } else if (this.#begun) {
      this.#log.note({ kind: on ? "resumed" : "paused", at: this.#at() });
    }
    this.#describe();
    this.#report();
  }

  #moved(ms: number): void {
    this.position = ms;
    if (this.#sounding && Date.now() - this.#reported > REPORT_EVERY) this.#report();
    if (this.duration > 0 && this.duration - ms < PREPARE_BEFORE) void this.#prepare();
  }

  async #prepare(): Promise<void> {
    const next = this.#after;
    if (next === undefined || this.repeat === "one") return;
    const track = await fetchTrack(next.track).catch(() => undefined);
    // The queue may have been edited while the song was fetched.
    const still = sections(this.#queue);
    if (track !== undefined && (still.queued[0] ?? still.following[0])?.id === next.id) this.#deck.prepare(source(track));
  }

  #level(): void {
    const whole = this.#queue?.state?.context?.source.kind === "album" && !this.shuffled;
    this.#deck.loud(prefs.volume, prefs.levelling && this.track !== undefined ? levelled(this.track, whole) : 1);
  }

  #at(): number {
    return Math.round(this.#deck.position);
  }

  // --- Other devices ---------------------------------------------------------------------------

  #report(): void {
    this.#reported = Date.now();
    live.send({
      type: "state",
      playing: this.#sounding,
      position_ms: this.#at(),
      entry: this.#current()?.id ?? null,
    });
  }

  #share(view: Shared): void {
    this.#shared = view;
    clearInterval(this.#ticker);
    if (!this.elsewhere) return;
    if (this.#sounding) this.#deck.pause();
    // The other device reports now and then; in between, the clock runs here.
    const heard = Date.now();
    const show = (): void => {
      this.position = view.position_ms + (view.playing ? Date.now() - heard : 0);
    };
    show();
    if (view.playing) this.#ticker = setInterval(show, 250);
  }

  async #obey(order: Order): Promise<void> {
    switch (order.kind) {
      case "start":
        this.#queue = await this.#read();
        if (order.play) this.#do(() => this.#playHere(order.position_ms));
        else await this.#show(order.position_ms);
        break;
      case "stop":
      case "pause":
        this.#deck.pause();
        break;
      case "play":
        if (!this.#sounding) this.#do(() => this.#playHere());
        break;
      case "seek":
        this.seek(order.position_ms);
        break;
      case "next":
        this.next();
        break;
      case "previous":
        this.previous();
        break;
      case "volume":
        prefs.volume = order.percent;
        this.#level();
        break;
    }
  }

  // --- The system's media keys and lock screen -------------------------------------------------

  #mediaKeys(): void {
    if (!("mediaSession" in navigator)) return;
    const on = (action: MediaSessionAction, then: (d: MediaSessionActionDetails) => void): void => {
      navigator.mediaSession.setActionHandler(action, then);
    };
    on("play", this.toggle);
    on("pause", this.toggle);
    on("nexttrack", this.next);
    on("previoustrack", this.previous);
    on("seekto", (d) => {
      if (d.seekTime !== undefined) this.seek(d.seekTime * 1000);
    });
  }

  #describe(): void {
    if (!("mediaSession" in navigator) || this.track === undefined) return;
    const { title, artist, album, cover_url } = this.track;
    const artwork = cover_url === null || cover_url === undefined ? [] : [{ src: cover_url }];
    navigator.mediaSession.metadata = new MediaMetadata({ title, artist, album, artwork });
    navigator.mediaSession.playbackState = this.#sounding ? "playing" : "paused";
  }
}
