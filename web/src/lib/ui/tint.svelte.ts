// What shows a cover takes a little of its colour: the player, and the top of an album's page
// (STYLE.md §4). The rule is in lib/tint.ts; here a picture is read and an element painted.
import type { Attachment } from "svelte/attachments";
import { MediaQuery } from "svelte/reactivity";
import { mediaUrl } from "../app";
import { prefs } from "../prefs.svelte";
import { pick, tinted, type Rgb } from "../tint";
import { pictureOf } from "../view";

/** Small enough to read at once, big enough to know the colour. */
const EDGE = 32;
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- nothing is drawn from it
const seen = new Map<string, Promise<Rgb | undefined>>();

async function read(url: string): Promise<Rgb | undefined> {
  const answer = await fetch(mediaUrl(`${url}${url.includes("?") ? "&" : "?"}size=64`));
  if (!answer.ok) throw new Error(String(answer.status));
  const picture = await createImageBitmap(await answer.blob());
  const canvas = new OffscreenCanvas(EDGE, EDGE).getContext("2d");
  if (canvas === null) return undefined;
  canvas.drawImage(picture, 0, 0, EDGE, EDGE);
  return pick(canvas.getImageData(0, 0, EDGE, EDGE).data);
}

function colourOf(url: string): Promise<Rgb | undefined> {
  const key = pictureOf(url);
  const known = seen.get(key);
  if (known !== undefined) return known;
  // A picture that didn't come is asked for again the next time.
  const asked = read(url).catch(() => { seen.delete(key); return undefined; });
  seen.set(key, asked);
  return asked;
}

/** What the theme says here, without the cover. */
function themed(el: HTMLElement): { ground: Rgb; ink: Rgb; accent: Rgb } {
  const probe = document.createElement("i");
  el.append(probe);
  const read = (name: string): Rgb => {
    probe.style.color = `var(--${name})`;
    const [r = 0, g = 0, b = 0] = (getComputedStyle(probe).color.match(/[\d.]+/g) ?? []).map(Number);
    return [r, g, b];
  };
  const out = { ground: read("panel"), ink: read("ink"), accent: read("accent") };
  probe.remove();
  return out;
}

const dark = new MediaQuery("prefers-color-scheme: dark");

/** Paints the element's `--panel`; give it the class `tinted`, so what derives from it follows. */
export function tint(url: () => string | null | undefined, most?: number): Attachment<HTMLElement> {
  return (el) => {
    const from = url();
    // Read here, so that another theme paints again.
    const look = `${prefs.theme} ${prefs.mode} ${String(dark.current)}`;
    if (look === "" || !prefs.coverColour || from === null || from === undefined) return;
    let current = true;
    void colourOf(from).then((cover) => {
      if (!current || cover === undefined) return;
      const { ground, ink, accent } = themed(el);
      el.style.setProperty("--panel", `rgb(${tinted(cover, ground, ink, accent, most).map(Math.round).join(" ")})`);
    });
    return () => {
      current = false;
      el.style.removeProperty("--panel");
    };
  };
}
