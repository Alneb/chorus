// One screen of a year's story as a picture to send, 1080 by 1920. Drawn here: nothing leaves the browser unless the
// person shares it.
import { mediaUrl } from "./app";
import { HABITS, type Screen } from "./wrapped";
import type { Schemas } from "./api/client";

const WIDE = 1080;
const TALL = 1920;
const EDGE = 84;
const FACE = '"Hanken Grotesk Variable", system-ui, sans-serif';

async function picture(url: string | undefined): Promise<ImageBitmap | undefined> {
  if (url === undefined) return undefined;
  try {
    const r = await fetch(mediaUrl(url));
    return r.ok ? await createImageBitmap(await r.blob()) : undefined;
  } catch {
    return undefined;
  }
}

/** `words` in lines no wider than `width`. */
function broken(on: CanvasRenderingContext2D, words: string, width: number): string[] {
  const lines: string[] = [];
  let line = "";
  for (const word of words.split(" ")) {
    const longer = line === "" ? word : `${line} ${word}`;
    if (line !== "" && on.measureText(longer).width > width) {
      lines.push(line);
      line = word;
    } else line = longer;
  }
  return [...lines, line];
}

/** Fill the box with the picture's middle. */
function cover(on: CanvasRenderingContext2D, p: ImageBitmap, x: number, y: number, w: number, h: number): void {
  const scale = Math.max(w / p.width, h / p.height);
  const [sw, sh] = [w / scale, h / scale];
  on.drawImage(p, (p.width - sw) / 2, (p.height - sh) / 2, sw, sh, x, y, w, h);
}

export async function wrappedCard(s: Screen, y: Schemas["Wrapped"]): Promise<Blob> {
  const canvas = document.createElement("canvas");
  [canvas.width, canvas.height] = [WIDE, TALL];
  const on = canvas.getContext("2d");
  if (on === null) throw new Error("This browser can’t draw the picture.");
  await document.fonts.ready;
  on.fillStyle = s.ground;
  on.fillRect(0, 0, WIDE, TALL);
  const shown = await picture(s.picture?.url);
  let at = 190;
  if (shown !== undefined && s.picture !== undefined) {
    const { as } = s.picture;
    on.save();
    if (as === "disc") {
      on.beginPath();
      on.arc(WIDE - 330, TALL - 560, 430, 0, 2 * Math.PI);
      on.clip();
      cover(on, shown, WIDE - 760, TALL - 990, 860, 860);
    } else if (as === "top") {
      cover(on, shown, 0, 0, WIDE, 940);
      at = 1070;
    } else if (as === "bottom") cover(on, shown, 0, 900, WIDE, TALL - 900);
    else cover(on, shown, EDGE, 330, WIDE - 2 * EDGE, 560);
    on.restore();
  }
  on.fillStyle = s.ink;
  const say = (words: string, font: string, height: number, x = EDGE, width = WIDE - EDGE - x): void => {
    on.font = `${font} ${FACE}`;
    for (const line of broken(on, words, width)) {
      on.fillText(line, x, at);
      at += height;
    }
  };
  if (s.over !== undefined) say(s.over, "500 46px", 60);
  at += 90;
  say(s.title, "900 144px", 136);
  if (s.big !== undefined) {
    at += 190;
    say(s.big, `900 ${s.big.length > 5 ? "240px" : "360px"}`, 110);
  }
  if (s.id === "end") at = 1010;
  if (s.text !== undefined) say(s.text, "500 48px", 62);
  at += 40;
  const rows = s.id === "end" ? [] : (s.rows ?? []);
  for (const r of rows) {
    const from = at;
    if (r.count !== undefined) {
      on.font = `800 48px ${FACE}`;
      on.textAlign = "right";
      on.fillText(r.count, WIDE - EDGE, from);
      on.textAlign = "left";
    }
    say(r.name, r.strong === true && r.count === undefined ? "800 72px" : "700 48px", 74, EDGE, WIDE - 2 * EDGE - (r.count === undefined ? 0 : 200));
    if (r.by !== undefined) say(r.by, "500 42px", 60);
    at += 14;
  }
  if (s.id === "personality" && y.personality) {
    for (const [i, [key, left, right]] of HABITS.entries()) {
      const h = 1330 + i * 120;
      on.font = `700 40px ${FACE}`;
      on.fillText(left, EDGE, h);
      on.textAlign = "right";
      on.fillText(right, WIDE - EDGE, h);
      on.textAlign = "left";
      on.globalAlpha = 0.25;
      on.fillRect(EDGE, h + 24, WIDE - 2 * EDGE, 14);
      on.globalAlpha = 1;
      on.beginPath();
      on.arc(EDGE + (WIDE - 2 * EDGE) * y.personality.is[key], h + 31, 24, 0, 2 * Math.PI);
      on.fill();
    }
  }
  if (s.id === "end") {
    const half = (WIDE - 2 * EDGE) / 2 - 20;
    const lists: [string, string[], number][] = [["Artists", y.artists.map((a) => a.artist.name), EDGE], ["Songs", y.songs.map((x) => x.track.title), EDGE + half + 40]];
    for (const [head, names, x] of lists) {
      at = 1010;
      say(head, "900 48px", 68, x, half);
      for (const n of names) say(n, "500 42px", 52, x, half);
    }
    at = 1660;
    say(y.minutes.toLocaleString("en"), "900 96px", 56, EDGE, half);
    say("minutes", "500 42px", 50, EDGE, half);
  }
  on.font = `800 44px ${FACE}`;
  on.fillText(`chorus ${String(y.year)}`, EDGE, TALL - 70);
  return new Promise((done, failed) => {
    canvas.toBlob((b) => { if (b === null) failed(new Error("The picture couldn’t be made.")); else done(b); }, "image/png");
  });
}
