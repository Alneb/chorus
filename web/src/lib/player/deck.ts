// The sound: two audio elements, one playing while the other loads what comes next.
import type { Schemas } from "../api/client";
import type { Track } from "../data";
import { Equaliser, mixed } from "./effects";
import { reaches } from "./onward";

/** Codecs by what a browser calls them; the rest is asked for as Opus or MP3. */
const TYPES: Partial<Record<Schemas["Codec"], string>> = {
  flac: "audio/flac",
  mp3: "audio/mpeg",
  aac: 'audio/mp4; codecs="mp4a.40.2"',
  opus: 'audio/ogg; codecs="opus"',
  vorbis: 'audio/ogg; codecs="vorbis"',
  wav: "audio/wav",
};

const probe = document.createElement("audio");
const plays = (type: string | undefined): boolean => type !== undefined && probe.canPlayType(type) !== "";

/** The track's URL, transcoded when this browser can't play its codec. */
export function source(track: Track): string | undefined {
  const url = track.stream_url;
  if (url === null || url === undefined) return undefined;
  if (plays(TYPES[track.codec])) return url;
  return `${url}${url.includes("?") ? "&" : "?"}format=${plays(TYPES.opus) ? "opus" : "mp3"}`;
}

/** An iPhone's browser leaves loudness to its buttons, and two songs at full strength are no mix. */
export const canMix = ((): boolean => {
  probe.volume = 0.5;
  return probe.volume === 0.5;
})();

const REFERENCE = -18;

/** The factor that brings a song (or its album) to the reference; never above 1, so never clipping. */
export function levelled(track: Track, wholeAlbum: boolean): number {
  const measured = track.loudness;
  if (measured === null || measured === undefined) return 1;
  const level = wholeAlbum ? (measured.album ?? measured.track) : measured.track;
  return Math.min(1, 10 ** ((REFERENCE - level.lufs_x100 / 100) / 20));
}

interface Hears {
  moved: (ms: number) => void;
  playing: (on: boolean) => void;
  waiting: (on: boolean) => void;
  buffered: (percent: number | undefined) => void;
  ended: () => void;
  failed: () => void;
  /** What was loaded to come next can't be had; it is no longer prepared. */
  unready: (why: string) => void;
}

interface Slot {
  sound: HTMLAudioElement;
  url: string | undefined;
}

export class Deck {
  #now: Slot;
  #next: Slot;
  #volume = 1;
  readonly #equaliser: Equaliser;
  /** The song before, still going out: from when, for how long, and how loud it was. */
  #mix: { timer: ReturnType<typeof setInterval>; since: number; ms: number; loud: number } | undefined;

  constructor(readonly hears: Hears) {
    this.#now = this.#slot();
    this.#next = this.#slot();
    this.#equaliser = new Equaliser(() => [this.#now.sound, this.#next.sound]);
  }

  #slot(): Slot {
    const sound = new Audio();
    sound.preload = "auto";
    const slot: Slot = { sound, url: undefined };
    const on = (name: string, then: () => void): void => {
      sound.addEventListener(name, () => {
        if (slot === this.#now && slot.url !== undefined) then();
      });
    };
    const measure = (): void => {
      if (slot !== this.#now || slot.url === undefined) return;
      if (!Number.isFinite(sound.duration) || sound.duration <= 0) {
        this.hears.buffered(undefined);
        return;
      }
      const ranges = sound.buffered;
      let end = 0;
      for (let i = 0; i < ranges.length; i++) {
        if (ranges.start(i) <= sound.currentTime + 1) end = Math.max(end, ranges.end(i));
      }
      if (end === 0 && ranges.length > 0) end = ranges.end(0);
      this.hears.buffered(Math.min(100, (end / sound.duration) * 100));
    };
    on("timeupdate", () => {
      this.hears.moved(sound.currentTime * 1000);
      measure();
    });
    on("progress", () => {
      if (slot === this.#now && slot.url !== undefined) measure();
    });
    on("durationchange", () => {
      if (slot === this.#now && slot.url !== undefined) measure();
    });
    on("play", () => {
      this.hears.playing(true);
    });
    on("pause", () => {
      if (!sound.ended) this.hears.playing(false);
    });
    on("waiting", () => {
      this.hears.waiting(true);
    });
    on("playing", () => {
      this.hears.waiting(false);
      measure();
    });
    on("ended", () => {
      this.hears.ended();
    });
    sound.addEventListener("error", () => {
      if (slot.url === undefined) return;
      if (slot === this.#now) {
        this.hears.failed();
        return;
      }
      // An element says only once that it failed. Put on later, it would be silent without a word.
      slot.url = undefined;
      this.hears.unready(sound.error?.message ?? "");
    });
    return slot;
  }

  get position(): number {
    return this.#now.sound.currentTime * 1000;
  }

  get paused(): boolean {
    return this.#now.sound.paused;
  }

  /** The song that is on has ended. */
  get over(): boolean {
    return this.#now.sound.ended;
  }

  /** The song that is on can't sound until it is put on again. */
  get broken(): boolean {
    return this.#now.sound.error !== null;
  }

  /** Load what probably comes next. */
  prepare(url: string | undefined): void {
    // The element is still going out; asked again as the song goes on.
    if (this.#mix !== undefined) return;
    if (url === undefined || url === this.#next.url || url === this.#now.url) return;
    this.#next.url = url;
    this.#next.sound.src = url;
  }

  /** The next song is loaded far enough to start. */
  ready(url: string | undefined): boolean {
    return url !== undefined && this.#next.url === url && this.#next.sound.readyState >= HTMLMediaElement.HAVE_FUTURE_DATA;
  }

  /** Put a song on, at once when it was prepared; then the one before may go out over `mix` ms. */
  put(url: string, at: number, mix = 0): void {
    this.#settle();
    const before = this.#now;
    if (this.#next.url === url && this.#next.sound.error === null) {
      [this.#now, this.#next] = [this.#next, this.#now];
    } else {
      before.url = url;
      before.sound.src = url;
    }
    if (before !== this.#now) {
      if (mix > 0 && !before.sound.paused) {
        this.#mix = { timer: setInterval(() => { this.#mixOn(); }, 50), since: performance.now(), ms: mix, loud: before.sound.volume };
      } else this.#empty(before);
    }
    this.#now.sound.volume = this.#mix === undefined ? this.#volume : 0;
    this.#now.sound.currentTime = at / 1000;
  }

  #mixOn(): void {
    if (this.#mix === undefined) return;
    const done = (performance.now() - this.#mix.since) / this.#mix.ms;
    if (done >= 1) {
      this.#settle();
      return;
    }
    const { old, now } = mixed(done);
    this.#next.sound.volume = this.#mix.loud * old;
    this.#now.sound.volume = this.#volume * now;
  }

  /** The song before is out, at once. */
  #settle(): void {
    if (this.#mix === undefined) return;
    clearInterval(this.#mix.timer);
    this.#mix = undefined;
    this.#empty(this.#next);
    this.#now.sound.volume = this.#volume;
  }

  #empty(slot: Slot): void {
    slot.url = undefined;
    slot.sound.pause();
    slot.sound.removeAttribute("src");
    if (slot === this.#now) this.hears.buffered(undefined);
  }

  async play(): Promise<void> {
    this.#equaliser.wake();
    await this.#now.sound.play();
  }

  pause(): void {
    this.#settle();
    this.#now.sound.pause();
  }

  stop(): void {
    this.#settle();
    this.#empty(this.#now);
    this.#empty(this.#next);
  }

  /** `false`: the song can't be sought that far, as it was still being made when it was asked for. */
  seek(ms: number): boolean {
    this.#settle();
    const { sound } = this.#now;
    sound.currentTime = ms / 1000;
    return sound.readyState < HTMLMediaElement.HAVE_METADATA || reaches(sound.seekable, ms);
  }

  /** `percent` as the ear hears it, times the song's level. */
  loud(percent: number, factor: number): void {
    this.#volume = Math.min(1, (percent / 100) ** 2 * factor);
    if (this.#mix === undefined) this.#now.sound.volume = this.#volume;
    else this.#mixOn();
  }

  /** In percent, for the song that is on and those after it. A browser keeps the pitch. */
  pace(percent: number): void {
    for (const { sound } of [this.#now, this.#next]) {
      // A song put on begins at the default.
      sound.defaultPlaybackRate = percent / 100;
      sound.playbackRate = percent / 100;
    }
  }

  equalise(bands: readonly number[]): void {
    this.#equaliser.tune(bands);
  }
}
