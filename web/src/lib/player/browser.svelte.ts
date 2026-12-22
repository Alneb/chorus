// The browser's player [G-338]. The server's queue is the only queue: every action is an edit of
// it, and what plays follows the answer. One device plays at a time (CONNECT.md): starting a song
// here takes over; the plain controls steer whichever device is playing.
import { api, type Schemas } from "../api/client";
import { messageOf, must, Refused, track as fetchTrack, type Track } from "../data";
import { live, type Order, type Shared } from "../live.svelte";
import { notices } from "../notices.svelte";
import { prefs } from "../prefs.svelte";
import { canMix, Deck, levelled, source } from "./deck";
import { CROSSFADES, leadsInto, PRESETS, SPEEDS, startsNow } from "./effects";
import type { SoundMenu } from "./sound";
import { waitsAfter } from "./loading";
import { atEnd, gapSaid, patience, pauseBefore, PREPARES, startAt, TRIES, untilPlay } from "./onward";
import { act, ACTIONS, artwork, placeOf, type Keys } from "./keys";
import { PlayLog } from "./plays";
import { failureReason } from "../streaming.svelte";
import { sections } from "./queue";
import { Playhead } from "./playhead";
import { queueing } from "./queue";
import { Queued } from "./queued.svelte";
import { next, whose, type Act, type Seat, type SeatEvent } from "./seat";
import type { Device, DeviceId, EntryId, Freshness, Player, Shuffler, Source, TrackId } from "./types";
import { Skips } from "./skips";
import { Wish } from "./wish.svelte";

type Queue = Schemas["QueueDto"];
type Op = Schemas["QueueOp"];

/** 53 random bits: the most a JavaScript number carries exactly. */
function seed(): number {
  const [a = 0, b = 0] = crypto.getRandomValues(new Uint32Array(2));
  return (a % 2 ** 21) * 2 ** 32 + b;
}

/** The browser plays nothing before a press on the page: `wantsPress` says so here, the message is for the other devices. */
class WantsPress extends Error {}

/** The server wasn't reached, or something in front of it answered for it. */
function away(e: unknown): boolean {
  return !(e instanceof Refused) || e.status >= 500;
}

/** A song that got this much further is asked for again when it breaks off once more. */
const MENDED = 10_000;
const REPORT_EVERY = 10_000;
const PREPARE_BEFORE = 25_000;
/** An answer to an edit or about the queue comes within this, or not at all. */
const ANSWERS_WITHIN = 20_000;
/** A start that is refused is refused at once; one that loads may take longer than the next command waits. */
const REFUSED_WITHIN = 1500;
/** After this many songs in a row without sound the player stops. */
const SILENT_AT_MOST = 3;

export class BrowserPlayer extends Queued implements Player {
  track: Track | undefined = $state.raw();
  position = $state(0);
  #sounding = $state(false);
  /** Our part in the session (seat.ts). */
  #seat: Seat = $state.raw("remote");
  #head = new Playhead();
  #turnedThere = new Wish<boolean>();
  #loudThere = new Wish<number>();
  waiting = $state(false);
  buffered = $state<number | undefined>(undefined);
  wantsPress = $state(false);
  #shared: Shared | undefined = $state.raw();

  /** Another device is the player, so the controls steer it. */
  elsewhere = $derived(
    this.#seat === "remote" && this.#shared?.active !== null && this.#shared?.active !== undefined && this.#shared.active !== live.me,
  );
  // Handed here and still loading, the song itself says so.
  movingTo = $derived(this.#shared?.active === live.me ? undefined : live.endpoints.find((e) => e.id === this.#shared?.moving_to)?.name);
  /** Another device is on a song whose queue edit is still on its way here. */
  #behind = $derived(this.elsewhere && this.#shared?.entry !== null && this.#shared?.entry !== undefined && this.#shared.entry !== this.queue?.current);
  freshness: Freshness = $derived(this.elsewhere && this.queue === undefined ? "checking" : "current");
  devices: Device[] = $derived(
    live.endpoints
      .filter((e) => e.can_play)
      .map((e) => {
        const here = e.id === live.me;
        const chosen = this.elsewhere ? e.id === this.#shared?.active : here;
        return { id: e.id, name: here ? "This browser" : e.name, here, chosen, reconnecting: e.presence === "reconnecting" };
      }),
  );
  playing = $derived(this.elsewhere ? this.#turnedThere.over(this.#shared?.playing ?? false) : this.#sounding);
  duration = $derived(this.track?.duration_ms ?? 0);
  volume = $derived(this.elsewhere ? this.#loudThere.over(this.#shared?.volume ?? prefs.volume) : prefs.volume);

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
      this.#watch(on);
      if (!on) this.#sounds();
    },
    buffered: (percent) => {
      this.buffered = percent;
    },
    ended: () => {
      if (this.#mixing !== this.#loaded) void this.#finished();
    },
    failed: () => {
      this.#trace("the stream failed");
      void this.#broke();
    },
    unready: (why) => {
      this.#trace(`loading it ahead failed (${why})`);
      this.#unready = { entry: this.#ready?.entry, times: (this.#unready?.entry === this.#ready?.entry ? this.#unready?.times ?? 0 : 0) + 1 };
    },
  });
  #log = new PlayLog();
  #skips = new Skips();
  /** The entry on the deck, and whether its play was begun in the log. */
  #loaded: number | undefined;
  /** The entry that goes out while the next one starts, and the one loaded to come after it. */
  #mixing: number | undefined;
  #ready: { entry: number; track: Track } | undefined;
  /** Loading this entry ahead failed so often. */
  #unready: { entry: number | undefined; times: number } | undefined;
  /** Since a song ended: what was done for the next one, for the server's log should it come late. */
  #gap: { ended: number | undefined; steps: string[] } = { ended: undefined, steps: [] };
  stopsAfterSong = false;
  /** The song the browser was told of. */
  #described: Track | undefined;
  #begun = false;
  /** Whether the song on the deck has made a sound: until then nobody is told that it plays. */
  #heard = false;
  /** What the music needs the server for, asked again until it answers; without a timer, when the user presses play. */
  #waits: { again: () => Promise<void>; tries: number; timer: ReturnType<typeof setTimeout> | undefined } | undefined;
  #stall: ReturnType<typeof setTimeout> | undefined;
  /** Where the song broke off last. */
  #brokeAt: number | undefined;
  /** Skips asked for and not done yet. */
  #skipping = 0;
  /** Songs in a row that gave no sound. */
  #silent = 0;
  #reported = 0;
  #edits: Promise<unknown> = Promise.resolve();
  #ticker: ReturnType<typeof setInterval> | undefined;

  async start(): Promise<void> {
    live.start({
      queueChanged: (restored) => {
        if (restored === true) this.#afresh = true;
        void this.#refresh().catch(() => undefined);
      },
      queueIs: (queue) => {
        // After the edits made here: one of them may be what this tells of.
        this.#do(() => this.#took(queue));
      },
      command: (order) => {
        this.#obey(order);
      },
      shared: (view) => {
        this.#share(view);
      },
      back: () => {
        this.#on({ back: { sounding: this.#sounding } });
        // The queue may have changed meanwhile.
        void this.#refresh().catch(() => undefined);
        if (this.#waits?.timer !== undefined) this.#goOn();
      },
      sounds: () => this.#sounding,
      refused: (why) => {
        notices.say(why);
        // What was just asked may be what failed: show what is true.
        this.#turnedThere.drop();
        this.#loudThere.drop();
      },
    });
    this.#mediaKeys();
    this.#equalise();
    this.#deck.pace(prefs.speed);
    window.addEventListener("pagehide", () => {
      if (this.#begun && !this.#deck.paused) this.#log.note({ kind: "paused", at: this.#at() });
      if (!this.#heard) this.#tellGap();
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
      await this.#pick({ op: "play_context", source: from, tracks: [...tracks], start: at ?? null, seed: seed() });
    });
  }

  shuffle(from: Source, tracks: readonly TrackId[]): void {
    if (tracks.length === 0) return;
    this.#do(async () => {
      if (!this.shuffled) await this.#edit({ op: "set_shuffle", shuffle: this.shuffler, seed: seed() });
      await this.#pick({ op: "play_context", source: from, tracks: [...tracks], start: null, seed: seed() });
    });
  }

  playNext(tracks: readonly TrackId[]): void {
    this.#do(async () => {
      const said = this.joined(tracks, true);
      await this.#edit({ op: "play_next", tracks: [...tracks] });
      notices.say(...said);
    });
  }

  enqueue(tracks: readonly TrackId[]): void {
    this.#do(async () => {
      const said = this.joined(tracks, false);
      await this.#edit({ op: "append", tracks: [...tracks] });
      notices.say(...said);
    });
  }

  fill(track: TrackId, beside: TrackId, after: boolean): boolean {
    const entry = this.entryOf(beside);
    if (entry === undefined) return false;
    this.#do(() => this.#edit({ op: "fill", tracks: [track], beside: entry, after }));
    return true;
  }

  jump(entry: EntryId): void {
    this.#do(async () => {
      this.#leave("skipped");
      await this.#pick({ op: "jump", entry: entry });
    });
  }

  protected change(ops: readonly Schemas["QueueOp"][]): void {
    this.#do(async () => {
      for (const op of ops) await this.#edit(op);
    });
  }

  arrange(entries: readonly EntryId[], beside: EntryId, after: boolean): void {
    this.#do(() => this.#edit({ op: "arrange", entries: [...entries], beside, after }));
  }

  intoQueue(entries: readonly EntryId[]): void {
    this.#do(async () => {
      for (const op of queueing(entries, this.queued)) await this.#edit(op);
    });
  }

  toggle = (): void => {
    this.#want(!this.playing);
  };

  /** Counts the presses here: "play" may still wait for its turn when "pause" comes. */
  #wish = 0;
  /** What the last press asked for. */
  #wanted = true;

  /** Play, or pause: asked twice it changes nothing, and the last one asked counts. */
  #want(on: boolean): void {
    const wish = ++this.#wish;
    this.#wanted = on;
    // The server is away and the music waits for it: paused, it doesn't start by itself when it is back.
    if (!on && this.#waits !== undefined) this.#waits = untilPlay(this.#waits);
    if (on === this.playing) return;
    if (this.elsewhere) {
      this.#steer({ kind: on ? "play" : "pause" });
      this.#turnedThere.make(on);
      this.#head.turned(on, Date.now());
      return;
    }
    if (!on) this.#hold();
    else if (this.#waits !== undefined) this.#goOn();
    else this.#do(() => this.#playHere(undefined, () => wish === this.#wish));
  }

  /** Between two songs nothing sounds that could be paused: the next one then waits for "play". */
  #hold(): void {
    if (this.#deck.paused) this.#turned(false);
    else this.#deck.pause();
  }

  pressed(play: boolean): void {
    this.wantsPress = false;
    // From where the other device is meanwhile, if the music went back to it.
    if (play) this.#do(() => this.#playHere());
  }

  next = (): void => {
    if (this.elsewhere) {
      this.#steer({ kind: "next" });
      return;
    }
    this.#skip("advance");
  };

  previous = (): void => {
    if (this.elsewhere) {
      this.#steer({ kind: "previous" });
      return;
    }
    if (this.position > 4000) this.seek(0);
    else this.#skip("previous");
  };

  seek(ms: number): void {
    const to = Math.round(Math.max(0, Math.min(ms, this.duration)));
    if (this.elsewhere) {
      this.#steer({ kind: "seek", position_ms: to, entry: this.#shared?.entry ?? null });
      this.#head.went(to, Date.now());
      this.position = to;
      return;
    }
    if (this.#begun) this.#log.note({ kind: "seeked", from: this.#at(), to });
    this.#deck.seek(to);
    this.position = to;
    this.#place();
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
    if (this.elsewhere) {
      this.#steer({ kind: "volume", percent: Math.round(percent) });
      this.#loudThere.make(Math.round(percent));
      return;
    }
    prefs.volume = percent;
    this.#level();
    this.#report();
  }

  transfer(to: DeviceId): void {
    // Here too it goes through the server: the other device plays on until we answer.
    const play = to === live.me || this.playing;
    if (this.#connected()) live.send({ type: "transfer", to, play, position_ms: Math.round(this.position) });
  }

  sound(): Promise<SoundMenu> {
    const off = "Off";
    return Promise.resolve({
      level: { names: [off, "Every song about as loud"], now: prefs.levelling ? 1 : 0 },
      crossfade: { names: canMix ? CROSSFADES.map((s) => (s === 0 ? off : `${s.toString()} seconds`)) : [off], now: canMix ? Math.max(0, CROSSFADES.findIndex((s) => s === prefs.crossfade)) : 0 },
      equaliser: { names: PRESETS.map((p) => p.name), now: Math.max(0, PRESETS.findIndex((p) => p.name === prefs.equaliser)) },
      speed: { names: SPEEDS.map((s) => `${(s / 100).toString()}×`), now: Math.max(0, SPEEDS.findIndex((s) => s === prefs.speed)) },
    });
  }

  setSound(kind: keyof SoundMenu, which: number): Promise<SoundMenu> {
    if (kind === "level") prefs.levelling = which > 0;
    else if (kind === "crossfade") prefs.crossfade = CROSSFADES[which] ?? 0;
    else if (kind === "speed") prefs.speed = SPEEDS[which] ?? 100;
    else prefs.equaliser = PRESETS[which]?.name ?? PRESETS[0].name;
    this.#level();
    this.#equalise();
    if (kind === "speed") {
      this.#deck.pace(prefs.speed);
      this.#place();
      this.#report();
    }
    return this.sound();
  }

  // --- The queue -------------------------------------------------------------------------------

  /** One edit at a time, in order; a failure is shown and doesn't stop the next one. */
  #do(what: () => Promise<unknown>): void {
    const done = this.#edits.then(what);
    this.#edits = done.catch(() => undefined);
    notices.attempt(done.catch((e: unknown) => {
      if (!(e instanceof WantsPress)) throw e;
    }));
  }

  async #edit(op: Op, play = false): Promise<void> {
    for (let tries = 0; tries < 4; tries++) {
      const expect = this.queue?.version ?? (await this.#read()).version;
      const answer = await api.POST("/api/queue", { body: { expect, op, play }, signal: AbortSignal.timeout(ANSWERS_WITHIN) });
      if (answer.response.status === 409) {
        // Someone edited first: the same intent on the newer queue.
        this.queue = await this.#read();
        continue;
      }
      this.queue = must<Queue>(answer);
      return;
    }
    throw new Refused("Another device keeps changing the queue. Try again.", 409);
  }

  async #read(): Promise<Queue> {
    return must(await api.GET("/api/queue", { signal: AbortSignal.timeout(ANSWERS_WITHIN) }));
  }

  async #refresh(resume = false): Promise<void> {
    const before = this.queue?.version;
    const queue = await this.#read();
    if (this.#afresh || queue.version !== before) await this.#took(queue, resume);
  }

  /** A backup was restored on the server: the next queue it tells counts, however low its number. */
  #afresh = false;

  /** The server's queue, when it is news: an edit made here meanwhile may be newer. */
  async #took(queue: Queue, resume = false): Promise<void> {
    if (!this.#afresh && queue.version <= (this.queue?.version ?? -1)) return;
    this.#afresh = false;
    this.queue = queue;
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
    if (position !== undefined && !this.elsewhere) this.position = startAt(position, this.track.duration_ms);
    this.#describe();
  }

  #current(): Schemas["Entry"] | undefined {
    const q = this.queue;
    return q?.entries.find((e) => e.id === q.current);
  }

  // --- The sound -------------------------------------------------------------------------------

  /** An edit that picks a song, which plays where the music is: on the device that plays (the server tells it), else here. */
  async #pick(op: Op): Promise<void> {
    const there = this.elsewhere;
    await this.#edit(op, there);
    if (there) await this.#show();
    else await this.#playHere(0);
  }

  /** Make the sound follow the queue's current entry, from `position` or where it stands. */
  async #playHere(position?: number, still: () => boolean = () => true, mix = 0): Promise<void> {
    if (!still()) return;
    this.#waitsNoMore();
    const current = this.#current();
    if (current === undefined) {
      this.#silence();
      return;
    }
    if (this.#loaded !== current.id || position !== undefined || this.#deck.broken) {
      const track = await fetchTrack(current.track);
      if (!still()) return;
      const url = source(track);
      this.track = track;
      if (url === undefined) throw new Refused(`“${track.title}” has no file or stream to play.`, 404);
      const at = startAt(position ?? this.position, track.duration_ms);
      if (this.#begun) this.#leave("skipped");
      this.#loaded = current.id;
      this.#brokeAt = undefined;
      this.position = at;
      this.waiting = waitsAfter("put");
      this.buffered = undefined;
      this.#mixing = undefined;
      this.#heard = false;
      this.#deck.put(url, at, mix);
      this.#trace("put on");
      this.#watch(true);
      this.#level();
      this.#skips = new Skips();
      if (track.streamed !== null && track.streamed !== undefined) void this.#askSkips(track.id, current.id);
    } else if (Math.abs(this.#deck.position - this.position) > 1500) {
      // Another device played on from where this one left the song.
      this.#deck.seek(this.position);
    }
    // Claimed before the sound starts: the server tells the other device to stop.
    this.#on(live.connected ? "played" : "played_offline");
    await this.#sound();
  }

  /** Asked while it plays already: the answer may take seconds, and without one the song plays in full. */
  async #askSkips(track: TrackId, entry: EntryId): Promise<void> {
    const parts = await api.GET("/api/library/tracks/{id}/skips", { params: { path: { id: track } } }).then((r) => r.data, () => undefined);
    if (parts !== undefined && this.#loaded === entry) this.#skips = new Skips(parts);
  }

  /** Start it. The next command doesn't wait until it sounds: that may take as long as the stream does. */
  async #sound(): Promise<void> {
    const refused = this.#deck.play().then(
      () => false,
      // The element's own error event deals with the rest.
      (e: unknown) => e instanceof DOMException && e.name === "NotAllowedError",
    );
    const enough = new Promise<false>((done) => setTimeout(() => { done(false); }, REFUSED_WITHIN));
    if (!(await Promise.race([refused, enough]))) return;
    this.#sounding = false;
    this.waiting = waitsAfter("refused");
    this.#watch(false);
    this.wantsPress = true;
    // We said we would play: the others must see that we wait for the press.
    this.#report();
    throw new WantsPress("the browser there wants a press on the page before it plays sound");
  }

  /** The song on the deck makes its first sound. */
  #sounds(): void {
    if (this.#heard) return;
    this.#heard = true;
    this.#silent = 0;
    this.#tellGap();
    this.wantsPress = false;
    this.#begins();
    this.#describe();
    this.#report();
  }

  #begins(): void {
    if (this.#begun || !this.#heard || !this.#sounding || this.track === undefined) return;
    this.#log.begin(this.track.id, this.#at());
    this.#begun = true;
  }

  /** `what` was done or went wrong for the next song. */
  #trace(what: string): void {
    const { ended, steps } = this.#gap;
    if (steps.length >= 12) return;
    const when = ended === undefined ? "before the end" : `after ${((Date.now() - ended) / 1000).toFixed(1)} s`;
    steps.push(`${what} ${when}${document.visibilityState === "hidden" ? " (hidden)" : ""}`);
  }

  /** The next song sounds, or the page goes: a late one is told to the server's log. */
  #tellGap(): void {
    const { ended, steps } = this.#gap;
    this.#gap = { ended: undefined, steps: [] };
    const said = ended === undefined ? undefined : gapSaid(ended, Date.now(), steps);
    if (said !== undefined) live.send({ type: "trouble", what: said });
  }

  /** A connection can die without a word: audio that doesn't come is a broken stream, or at the very end the end. */
  #watch(waits: boolean): void {
    clearTimeout(this.#stall);
    if (!waits) return;
    this.#stall = setTimeout(() => {
      if (!this.#sounding || !this.waiting) return;
      if (atEnd(this.position, this.duration)) void this.#finished();
      else void this.#broke();
    }, patience(this.position, this.duration));
  }

  #silence(): void {
    this.#waitsNoMore();
    this.#watch(false);
    this.wantsPress = false;
    this.#deck.stop();
    this.#loaded = undefined;
    this.#begun = false;
    this.#sounding = false;
    this.waiting = waitsAfter("silent");
    this.buffered = undefined;
    this.track = undefined;
    this.position = 0;
    this.#describe();
  }

  /** Of a burst of skips only the last song is loaded; the others are only passed in the queue. */
  #skip(op: "advance" | "previous"): void {
    this.#skipping += 1;
    this.#do(async () => {
      this.#skipping -= 1;
      await this.#step(op);
    });
  }

  async #step(op: "advance" | "previous"): Promise<void> {
    const from = this.queue?.current ?? null;
    this.#leave("skipped");
    await this.#edit({ op, from });
    if (this.#skipping > 0) return;
    await this.#playHere(0);
  }

  #leave(reason: Schemas["EndReason"]): void {
    if (this.#begun) this.#log.note({ kind: "ended", at: this.#at(), reason });
    this.#begun = false;
  }

  async #finished(mix = 0): Promise<void> {
    this.position = this.duration;
    this.#leave("completed");
    this.#gap.ended = Date.now();
    if (this.repeat === "one") {
      this.#do(() => this.#playHere(0));
      return;
    }
    const from = this.queue?.current ?? null;
    this.#do(async () => {
      try {
        await this.#edit({ op: "advance", from });
        this.#trace("the queue went on");
        if (!this.#sounding) {
          // Paused between the two.
          this.#mixing = undefined;
          await this.#show(0);
          this.#describe();
          this.#report();
          return;
        }
        await this.#playHere(0, undefined, mix);
      } catch (e) {
        this.#trace(`failed: ${e instanceof Error ? e.message : "?"}`);
        // Mixed over its end, the song may not be over yet: then its own end asks again.
        if (this.#mixing === undefined || mix === 0 || this.#deck.over) this.#endsWithout(from, e);
      } finally {
        this.#mixing = undefined;
      }
      if (this.#current() === undefined) this.#report();
    });
    await this.#edits;
  }

  /** The song `from` is over, and going on failed with `why`. */
  #endsWithout(from: EntryId | null, why: unknown): void {
    if (why instanceof WantsPress) throw why;
    if (away(why)) {
      this.#awaits(0, async () => {
        // The edit may have arrived though its answer didn't.
        this.queue = await this.#read();
        if ((this.queue.current ?? null) === from) await this.#edit({ op: "advance", from });
        await this.#playHere(0);
      });
      return;
    }
    // The next song itself: the one after it.
    notices.say(messageOf(why));
    this.#passOver(messageOf(why));
  }

  /** The server doesn't answer: `again` until it does, and it is said that the music waits. */
  #awaits(tries: number, again: () => Promise<void>): void {
    if (this.#begun && this.#sounding) this.#log.note({ kind: "paused", at: this.#at() });
    this.#sounding = false;
    this.waiting = waitsAfter("paused");
    this.#watch(false);
    this.#report();
    if (tries === 0) notices.say("The server doesn't answer. The music goes on when it does.");
    if (tries === TRIES) notices.say("The server can't be reached. Press play to try again.");
    this.#waits = tries === TRIES ? { again, tries: 0, timer: undefined } : { again, tries, timer: setTimeout(this.#goOn, pauseBefore(tries)) };
  }

  #waitsNoMore(): void {
    clearTimeout(this.#waits?.timer);
    this.#waits = undefined;
  }

  readonly #goOn = (): void => {
    const waits = this.#waits;
    if (waits === undefined) return;
    this.#waitsNoMore();
    const wish = this.#wish;
    const paused = (): boolean => wish !== this.#wish && !this.#wanted;
    this.#do(async () => {
      if (this.#sounding || this.elsewhere) return;
      try {
        await waits.again();
        if (paused()) this.#hold();
      } catch (e) {
        if (!away(e) || e instanceof WantsPress) throw e;
        this.#awaits(waits.tries + 1, waits.again);
        if (paused() && this.#waits !== undefined) this.#waits = untilPlay(this.#waits);
      }
    });
  };

  /** The song on the deck once more, from where it stands and with a fresh address: the same play goes on. */
  async #anew(track: Track): Promise<void> {
    const url = source(await fetchTrack(track.id, true));
    // Another song was put on meanwhile.
    if (this.track?.id !== track.id) return;
    if (url === undefined) throw new Refused("it has no file or stream", 404);
    this.waiting = waitsAfter("put");
    this.#heard = false;
    this.#deck.put(url, this.position);
    this.#watch(true);
    await this.#sound();
  }

  /** A stream that failed is tried once more where it broke, then skipped with a word about it. */
  async #broke(): Promise<void> {
    const track = this.track;
    const entry = this.#loaded;
    if (track === undefined) return;
    if (this.#brokeAt === undefined || this.position > this.#brokeAt + MENDED) {
      this.#brokeAt = this.position;
      try {
        await this.#anew(track);
        return;
      } catch (e) {
        if (e instanceof WantsPress) return;
        if (away(e)) {
          this.#awaits(0, async () => {
            if (this.#loaded === entry) await this.#anew(track);
          });
          return;
        }
      }
    }
    const why = await failureReason(track.id);
    notices.say(why === undefined ? `“${track.title}” could not be played.` : `“${track.title}” could not be played: ${why}`);
    this.#leave("error");
    this.#passOver(why ?? "the song can't be played");
  }

  /** One song is passed over; several in a row mean that something else is wrong. */
  #passOver(why: string): void {
    this.#silent += 1;
    if (this.#silent < SILENT_AT_MOST && this.#after !== undefined) {
      this.#skip("advance");
      return;
    }
    this.#silent = 0;
    this.#cannot(why);
    this.#sounding = false;
    this.waiting = waitsAfter("silent");
    this.#watch(false);
    this.#report();
  }

  #turned(on: boolean): void {
    this.#sounding = on;
    // Played again before it loaded, the element says itself that it waits.
    if (!on) {
      this.waiting = waitsAfter("paused");
      this.#watch(false);
    }
    if (on && !this.#begun) this.#begins();
    else if (this.#begun) {
      this.#log.note({ kind: on ? "resumed" : "paused", at: this.#at() });
    }
    this.#describe();
    this.#report();
  }

  #moved(ms: number): void {
    if (this.#mixing !== undefined && this.#mixing === this.#loaded) return;
    this.position = ms;
    const past = this.#sounding ? this.#skips.take(ms, this.duration) : undefined;
    if (past !== undefined) {
      this.seek(past);
      return;
    }
    if (this.#sounding && Date.now() - this.#reported > REPORT_EVERY) this.#report();
    if (this.duration > 0 && this.duration - ms < PREPARE_BEFORE) void this.#prepare();
    if (this.#mixes(this.duration - ms)) {
      this.#mixing = this.#loaded;
      void this.#finished(prefs.crossfade * 1000);
    }
  }

  /** The next song starts now, over the end of this one. */
  #mixes(left: number): boolean {
    const next = this.#after;
    if (!canMix || !this.#sounding || this.stopsAfterSong || this.repeat === "one" || this.track === undefined) return false;
    if (!startsNow(left, this.duration, prefs.crossfade) || next === undefined || this.#ready?.entry !== next.id) return false;
    return !leadsInto(this.track, this.#ready.track) && this.#deck.ready(source(this.#ready.track));
  }

  /** The entry whose facts are being fetched to load it ahead. */
  #asking: number | undefined;

  async #prepare(): Promise<void> {
    const next = this.#after;
    if (next === undefined || this.repeat === "one") return;
    const failed = this.#unready?.entry === next.id ? this.#unready.times : 0;
    if (failed >= PREPARES || this.#asking === next.id) return;
    this.#asking = next.id;
    const again = failed > 0 && this.#ready?.entry === next.id && !this.#deck.ready(source(this.#ready.track));
    const track = await fetchTrack(next.track, again).catch(() => undefined);
    this.#asking = undefined;
    // The queue may have been edited while the song was fetched.
    const still = sections(this.queue);
    if (track !== undefined && (still.queued[0] ?? still.following[0])?.id === next.id) {
      this.#ready = { entry: next.id, track };
      this.#deck.prepare(source(track));
    }
  }

  #equalise(): void {
    this.#deck.equalise((PRESETS.find((p) => p.name === prefs.equaliser) ?? PRESETS[0]).bands);
  }

  #level(): void {
    const whole = this.queue?.state?.context?.source.kind === "album" && !this.shuffled;
    this.#deck.loud(prefs.volume, prefs.levelling && this.track !== undefined ? levelled(this.track, whole) : 1);
  }

  #at(): number {
    return Math.round(this.#deck.position);
  }

  // --- Other devices ---------------------------------------------------------------------------

  #connected(): boolean {
    if (!live.connected) notices.say("There is no connection to the server right now.");
    return live.connected;
  }

  #steer(command: Schemas["Remote"]): void {
    if (this.#connected()) live.send({ type: "command", command });
  }

  /** Move our seat, and do what that calls for (what a `start` needs is `#obey`'s). */
  #on(event: SeatEvent): Act | null {
    const [seat, act] = next(this.#seat, event);
    this.#seat = seat;
    if (act === "claim") live.send({ type: "claim", position_ms: Math.round(this.position), entry: this.#current()?.id ?? null, speed: prefs.speed });
    else if (act === "report") this.#report();
    else if (act === "silence") {
      this.#waitsNoMore();
      if (!this.#sounding) this.waiting = waitsAfter("paused");
      this.#deck.pause();
    }
    else if (act !== null) live.send({ type: "ack", epoch: act.begin });
    return act;
  }

  /** Only the player reports, in its turn: anything else the server would take for stale. */
  #report(): void {
    if (typeof this.#seat !== "object") return;
    // Loading, it says nothing yet: "playing" is for sound.
    if (this.#sounding && !this.#heard) return;
    this.#reported = Date.now();
    live.send({
      type: "state",
      epoch: this.#seat.player,
      playing: this.#sounding,
      position_ms: this.#at(),
      entry: this.#current()?.id ?? null,
      volume: Math.round(prefs.volume),
      speed: prefs.speed,
    });
  }

  /** Nothing sounds in our turn: music that was just handed here goes back, and the other devices hear why. */
  #cannot(why: string): void {
    if (typeof this.#seat === "object") live.send({ type: "could_not_play", epoch: this.#seat.player, why });
  }

  /** Do what another device asked for; that it failed is told there. */
  #ordered(what: () => Promise<unknown>): void {
    this.#do(async () => {
      try {
        await what();
      } catch (e) {
        this.#cannot(messageOf(e));
        throw e;
      }
    });
  }

  #share(view: Shared): void {
    const before = this.elsewhere;
    if (view.entry !== this.#shared?.entry) {
      this.#head.reset();
      // The song the press was for is over.
      if (this.elsewhere) this.wantsPress = false;
    }
    this.#shared = view;
    this.#on({ session: { whose: whose(view, live.me), sounding: this.#sounding } });
    clearInterval(this.#ticker);
    this.#describe();
    if (!this.elsewhere) {
      // The other device left: the song waits here, where the server kept it.
      if (before && this.#seat === "remote") this.position = view.position_ms;
      return;
    }
    this.#turnedThere.heard(view.playing);
    if (view.volume !== null && view.volume !== undefined) this.#loudThere.heard(view.volume);
    if (this.#behind) void this.#refresh().catch(() => undefined);
    // The other device reports now and then; in between, the clock runs here.
    this.#head.said(view.position_ms, view.playing, Date.now(), view.speed);
    const show = (): void => {
      this.position = Math.min(this.#head.at(Date.now()), this.duration || Infinity);
    };
    show();
    if (view.playing) this.#ticker = setInterval(show, 250);
  }

  /** The server hands playback here, in turn `epoch`. */
  async #begin(epoch: number, position: number, play: boolean): Promise<void> {
    const still = (): boolean => typeof this.#seat === "object" && this.#seat.player >= epoch;
    if (play) this.waiting = waitsAfter("put");
    // With the song at hand it starts at once; the queue's own news brings the rest.
    const known = this.queue !== undefined && this.queue.current !== null && this.queue.current === this.#shared?.entry;
    if (!known) {
      const queue = await this.#read();
      if (!still()) return;
      this.queue = queue;
    }
    if (play) await this.#playHere(position, still);
    else {
      await this.#show();
      this.position = startAt(position, this.track?.duration_ms);
    }
  }

  #obey(order: Order): void {
    switch (order.kind) {
      case "start":
        // Answered at once; the song may take seconds to load.
        if (this.#on({ start: order.epoch ?? 0 }) !== null) {
          this.#ordered(() => this.#begin(order.epoch ?? 0, order.position_ms, order.play));
        }
        break;
      case "stop":
        this.#on({ stop: order.epoch ?? Infinity });
        break;
      case "play_entry":
        this.#ordered(async () => {
          // The queue came just before, unless it is a long one.
          if (this.queue?.current !== order.entry) this.queue = await this.#read();
          // The edit's own news may have put the song on already.
          if (this.#sounding && this.#loaded === this.queue.current && this.position < 3000) return;
          await this.#playHere(0, () => this.#seat !== "remote");
        });
        break;
      case "pause":
        this.#hold();
        break;
      case "play":
        if (!this.#sounding) this.#ordered(() => this.#playHere());
        break;
      case "seek":
        // One meant for the song before comes late.
        if (typeof order.entry !== "number" || order.entry === this.queue?.current) this.seek(order.position_ms);
        break;
      case "next":
        this.next();
        break;
      case "previous":
        this.previous();
        break;
      case "volume":
        this.setVolume(order.percent);
        break;
    }
  }

  // --- The system's media keys and lock screen -------------------------------------------------

  /** The keys do what the buttons here do: with another device playing, they steer it. */
  #mediaKeys(): void {
    if (!("mediaSession" in navigator)) return;
    const keys: Keys = {
      play: () => { this.#want(true); },
      pause: () => { this.#want(false); },
      next: this.next,
      previous: this.previous,
      seek: (ms) => { this.seek(ms); },
      at: () => this.position,
    };
    for (const action of ACTIONS) {
      try {
        navigator.mediaSession.setActionHandler(action, (d) => { act(keys, action, d); });
      } catch {
        // This browser doesn't know that key.
      }
    }
  }

  /** What the browser and the system show of the song. */
  #describe(): void {
    if (!("mediaSession" in navigator)) return;
    const session = navigator.mediaSession;
    const track = this.track;
    // Between two songs the next one's names may not be known yet: the session stays. Plasma gives the keys
    // to the last player that played for as long as it stays registered, else to the first it finds.
    if (track === undefined && (this.queue?.current ?? undefined) !== undefined) {
      session.playbackState = this.playing ? "playing" : "paused";
      return;
    }
    if (track === undefined) {
      session.metadata = null;
      session.playbackState = "none";
      this.#described = undefined;
      return;
    }
    // Set again it would be loaded again.
    if (this.#described !== track) {
      this.#described = track;
      const { title, artist, album, cover_url } = track;
      session.metadata = new MediaMetadata({ title, artist, album, artwork: artwork(cover_url, window.location.href) });
    }
    session.playbackState = this.playing ? "playing" : "paused";
    this.#place();
  }

  /** Where the song is: the browser counts on from there by itself. */
  #place(): void {
    if (!("mediaSession" in navigator) || !("setPositionState" in navigator.mediaSession)) return;
    navigator.mediaSession.setPositionState(placeOf(this.position, this.duration, this.elsewhere ? this.#shared?.speed : prefs.speed));
  }
}
