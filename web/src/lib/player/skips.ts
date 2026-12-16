// The parts of a stream that aren't music (SponsorBlock's talk, intros, sponsors), jumped over as the
// apps' player does (chorus-domain/src/skip.rs, client-core/src/player/source.rs). Pure.

export interface Part { start_ms: number; end_ms: number }

/** A shorter part is not worth a jump. */
const MIN_MS = 1000;
/** A jump to the end lands this long before it, so the song ends by itself, heard whole. */
const BEFORE_END_MS = 500;

export class Skips {
  #runs: Part[] = [];

  /** Overlapping or touching parts are one jump. */
  constructor(parts: readonly Part[] = []) {
    for (const p of [...parts].sort((a, b) => a.start_ms - b.start_ms)) {
      const last = this.#runs.at(-1);
      if (last !== undefined && p.start_ms <= last.end_ms) last.end_ms = Math.max(last.end_ms, p.end_ms);
      else this.#runs.push({ start_ms: p.start_ms, end_ms: p.end_ms });
    }
    this.#runs = this.#runs.filter((r) => r.end_ms - r.start_ms >= MIN_MS);
  }

  /** Where to jump from `at`, in a song this long (0: not known). Each part is skipped once: going back plays it. */
  take(at: number, duration: number): number | undefined {
    const run = this.#runs.find((r) => r.start_ms <= at && at < r.end_ms);
    if (run === undefined) return undefined;
    this.#runs = this.#runs.filter((r) => r.start_ms > run.end_ms);
    const to = duration > 0 ? Math.min(run.end_ms, duration - BEFORE_END_MS) : run.end_ms;
    return to > at ? to : undefined;
  }
}
