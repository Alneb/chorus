// The browser's own player: the keys of a keyboard or an earphone, and what the system shows of the song.
// The rules are pure, so `npm test` covers them; browser.svelte.ts gives them the player.

/** What the keys can do. `play` and `pause` say what they want: one that comes twice, or late, never does the opposite. */
export interface Keys {
  play: () => void;
  pause: () => void;
  next: () => void;
  previous: () => void;
  seek: (ms: number) => void;
  /** Where the song is, in milliseconds. */
  at: () => number;
}

/** A step of the browser's own buttons, where it names none. */
const STEP = 10;

export const ACTIONS = ["play", "pause", "stop", "nexttrack", "previoustrack", "seekto", "seekforward", "seekbackward"] as const;
export type Action = (typeof ACTIONS)[number];

export function act(keys: Keys, action: Action, details: { seekTime?: number | undefined; seekOffset?: number | undefined } = {}): void {
  switch (action) {
    case "play":
      keys.play();
      break;
    case "pause":
    case "stop":
      keys.pause();
      break;
    case "nexttrack":
      keys.next();
      break;
    case "previoustrack":
      keys.previous();
      break;
    case "seekto":
      if (details.seekTime !== undefined) keys.seek(details.seekTime * 1000);
      break;
    case "seekforward":
    case "seekbackward": {
      const step = (details.seekOffset ?? STEP) * 1000;
      keys.seek(keys.at() + (action === "seekforward" ? step : -step));
      break;
    }
  }
}

/** The song's place as the browser takes it, in seconds; `undefined` when its length isn't known. It refuses a
 *  position past the end. */
export function placeOf(at: number, duration: number, speed = 100): { duration: number; position: number; playbackRate: number } | undefined {
  if (!(duration > 0)) return undefined;
  return { duration: duration / 1000, position: Math.min(Math.max(0, at), duration) / 1000, playbackRate: speed / 100 };
}

/** The sizes the system may choose from: a small one for a notification, a large one for a lock screen. */
const EDGES = [128, 256, 512] as const;

/** A cover with full addresses: what shows it isn't the page. */
export function artwork(cover: string | null | undefined, page: string): { src: string; sizes: string }[] {
  if (cover === null || cover === undefined || cover === "") return [];
  return EDGES.map((edge) => {
    const url = new URL(cover, page);
    url.searchParams.set("size", String(edge));
    return { src: url.href, sizes: `${String(edge)}x${String(edge)}` };
  });
}
