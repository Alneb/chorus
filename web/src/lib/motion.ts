// How one page follows another on a phone (base.css, "Pages in motion"): the playing screen comes up
// from its small player and goes back down; any other page comes in over the last one. On a larger
// screen, where motion isn't wanted, or where the browser can't, the page just changes.
import { tick } from "svelte";

export type Motion = "up" | "down" | "in" | "back";

const playing = (path: string): boolean => path === "/now" || path.startsWith("/now/");

/** `undefined` within the playing screen: what opens over it moves by itself. */
export function motionOf(from: string, to: string, back: boolean): Motion | undefined {
  if (playing(from) && playing(to)) return undefined;
  if (playing(to)) return "up";
  if (playing(from)) return "down";
  return back ? "back" : "in";
}

export function moved(motion: Motion | undefined, change: () => void): void {
  const still = !window.matchMedia("(max-width: 720px) and (prefers-reduced-motion: no-preference)").matches;
  if (motion === undefined || still || !("startViewTransition" in document) || document.visibilityState === "hidden") {
    change();
    return;
  }
  document.documentElement.dataset["motion"] = motion;
  const transition = document.startViewTransition(async () => {
    change();
    await tick();
  });
  // Another page asked for meanwhile cuts this one short: the change itself is made all the same.
  transition.ready.catch(() => undefined);
}
