// A year or a month of listening as one picture to keep or send [G-228]. Drawn here, in the colours
// and type of the look one uses: nothing leaves the browser unless the person shares it.
import { mediaUrl } from "./app";
import { saveFrom } from "./saveFrom";
import type { Schemas } from "./api/client";
import { count, span } from "./format";

const WIDE = 1080;
const TALL = 1350;
const EDGE = 84;
const COVER = 132;

interface Row { name: string; by: string; cover: string | null | undefined; round: boolean }

/** A picture that can't be read leaves its place plain. */
export async function picture(url: string | null | undefined): Promise<ImageBitmap | null> {
  if (url === null || url === undefined) return null;
  try {
    const r = await fetch(mediaUrl(url));
    return r.ok ? await createImageBitmap(await r.blob()) : null;
  } catch {
    return null;
  }
}

/** `text` cut to what fits, with "…". */
function fitted(on: CanvasRenderingContext2D, text: string, width: number): string {
  if (on.measureText(text).width <= width) return text;
  const letters = Array.from(new Intl.Segmenter().segment(text), (s) => s.segment);
  while (letters.length > 1 && on.measureText(`${letters.join("")}…`).width > width) letters.pop();
  return `${letters.join("").trimEnd()}…`;
}

/** An empty sheet to draw on, and what makes a picture file of it. */
export function sheet(wide: number, tall: number): { on: CanvasRenderingContext2D; png: () => Promise<Blob> } {
  const canvas = document.createElement("canvas");
  canvas.width = wide;
  canvas.height = tall;
  const on = canvas.getContext("2d");
  if (on === null) throw new Error("This browser can’t draw the picture.");
  const png = (): Promise<Blob> => new Promise((done, failed) => {
    canvas.toBlob((b) => { if (b === null) failed(new Error("The picture couldn’t be made.")); else done(b); }, "image/png");
  });
  return { on, png };
}

export async function recapCard(name: string, r: Schemas["ListenRecap"]): Promise<Blob> {
  const { on, png } = sheet(WIDE, TALL);
  const look = getComputedStyle(document.body);
  // The tokens are `light-dark()` pairs: read as the page shows them.
  const probe = document.createElement("span");
  document.body.append(probe);
  const colour = (token: string): string => {
    probe.style.color = `var(${token})`;
    return getComputedStyle(probe).color;
  };
  const [ground, ink, soft, accent] = [colour("--panel"), colour("--ink"), colour("--ink-soft"), colour("--accent")];
  probe.remove();
  const title = look.getPropertyValue("--font-title");
  const text = look.getPropertyValue("--font-text");
  await document.fonts.ready;

  const say = (words: string, x: number, y: number, font: string, fill: string, width = WIDE - EDGE - x): void => {
    on.font = font;
    on.fillStyle = fill;
    on.fillText(fitted(on, words, width), x, y);
  };
  on.fillStyle = ground;
  on.fillRect(0, 0, WIDE, TALL);
  say(name, EDGE, 158, `800 92px ${title}`, ink);
  say([span(r.stats.heard_ms), count(r.stats.listens, "listen"), count(r.stats.artists, "artist")].join("  ·  "), EDGE, 218, `500 34px ${text}`, soft);

  const artists: Row[] = r.artists.slice(0, 3).map((h) => ({ name: h.artist.name, by: count(h.plays, "listen"), cover: h.artist.picture_url, round: true }));
  const songs: Row[] = r.songs.slice(0, 3).map((h) => ({ name: h.track.title, by: h.track.artist, cover: h.track.cover_url, round: false }));
  let y = 306;
  for (const [heading, rows] of [["Artists", artists], ["Songs", songs]] as const) {
    if (rows.length === 0) continue;
    say(heading, EDGE, y, `700 34px ${text}`, accent);
    y += 26;
    const covers = await Promise.all(rows.map((row) => picture(row.cover)));
    for (const [i, row] of rows.entries()) {
      on.save();
      on.beginPath();
      on.roundRect(EDGE, y, COVER, COVER, row.round ? COVER / 2 : 14);
      on.clip();
      on.fillStyle = soft;
      on.globalAlpha = 0.25;
      on.fillRect(EDGE, y, COVER, COVER);
      on.globalAlpha = 1;
      const cover = covers[i];
      if (cover !== null && cover !== undefined) {
        const side = Math.min(cover.width, cover.height);
        on.drawImage(cover, (cover.width - side) / 2, (cover.height - side) / 2, side, side, EDGE, y, COVER, COVER);
      }
      on.restore();
      say(row.name, EDGE + COVER + 32, y + 62, `700 42px ${text}`, ink);
      say(row.by, EDGE + COVER + 32, y + 108, `500 32px ${text}`, soft);
      y += COVER + 20;
    }
    y += 52;
  }
  say("chorus", EDGE, TALL - 50, `700 30px ${text}`, soft);
  return png();
}

/** Hand it to the system's share sheet where there is one for files, else save it. */
export async function shareCard(card: Blob, name: string): Promise<void> {
  const file = new File([card], `${name}.png`, { type: "image/png" });
  if ("canShare" in navigator && navigator.canShare({ files: [file] })) {
    try {
      await navigator.share({ files: [file] });
      return;
    } catch (e) {
      // Closed without sending: nothing more to do. Refused: saved instead.
      if (e instanceof DOMException && e.name === "AbortError") return;
    }
  }
  const at = URL.createObjectURL(file);
  saveFrom(at, file.name);
  setTimeout(() => { URL.revokeObjectURL(at); }, 10_000);
}
