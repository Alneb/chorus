// The sound: two audio elements, one playing while the other loads what comes next.
import type { Schemas } from "../api/client";
import type { Track } from "../data";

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
}

interface Slot {
  sound: HTMLAudioElement;
  url: string | undefined;
}

export class Deck {
  #now: Slot;
  #next: Slot;
  #volume = 1;

  constructor(readonly hears: Hears) {
    this.#now = this.#slot();
    this.#next = this.#slot();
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
    on("error", () => {
      this.hears.failed();
    });
    return slot;
  }

  get position(): number {
    return this.#now.sound.currentTime * 1000;
  }

  get paused(): boolean {
    return this.#now.sound.paused;
  }

  /** Load what probably comes next. */
  prepare(url: string | undefined): void {
    if (url === undefined || url === this.#next.url || url === this.#now.url) return;
    this.#next.url = url;
    this.#next.sound.src = url;
  }

  /** Put a song on, at once when it was prepared. */
  put(url: string, at: number): void {
    const before = this.#now;
    if (this.#next.url === url) {
      [this.#now, this.#next] = [this.#next, this.#now];
    } else {
      before.url = url;
      before.sound.src = url;
    }
    if (before !== this.#now) this.#empty(before);
    this.#now.sound.volume = this.#volume;
    this.#now.sound.currentTime = at / 1000;
  }

  #empty(slot: Slot): void {
    slot.url = undefined;
    slot.sound.pause();
    slot.sound.removeAttribute("src");
    if (slot === this.#now) this.hears.buffered(undefined);
  }

  async play(): Promise<void> {
    await this.#now.sound.play();
  }

  pause(): void {
    this.#now.sound.pause();
  }

  stop(): void {
    this.#empty(this.#now);
    this.#empty(this.#next);
  }

  seek(ms: number): void {
    this.#now.sound.currentTime = ms / 1000;
  }

  /** `percent` as the ear hears it, times the song's level. */
  loud(percent: number, factor: number): void {
    this.#volume = Math.min(1, (percent / 100) ** 2 * factor);
    this.#now.sound.volume = this.#volume;
  }
}
