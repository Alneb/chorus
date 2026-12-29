// A screen of a year's story as a picture to send, 1080 pixels wide: the card as it stands on the page, drawn anew
// from a copy that carries its own styles, letters and pictures. Nothing leaves the browser unless it is shared.
import { sheet } from "./recapCard";

const WIDE = 1080;

async function within(url: string): Promise<string> {
  const r = await fetch(url);
  if (!r.ok) throw new Error("A picture on it couldn’t be read.");
  const blob = await r.blob();
  return new Promise((done, failed) => {
    const reader = new FileReader();
    reader.onload = () => { done(typeof reader.result === "string" ? reader.result : ""); };
    reader.onerror = () => { failed(new Error("A picture on it couldn’t be read.")); };
    reader.readAsDataURL(blob);
  });
}

/** The page's letters with their files inside: a picture can't fetch any. */
async function letters(): Promise<string> {
  const faces = Array.from(document.styleSheets).flatMap((s) => Array.from(s.cssRules, (rule) => ({ rule, base: s.href ?? location.href })));
  const own = faces.map(async ({ rule, base }) => {
    const file = rule instanceof CSSFontFaceRule ? /url\("?([^")]+)"?\)/.exec(rule.cssText) : null;
    const [whole, url] = file ?? [];
    // Other alphabets' files only when the page has loaded them itself.
    if (whole === undefined || url === undefined) return "";
    const range = rule instanceof CSSFontFaceRule ? rule.style.getPropertyValue("unicode-range") : "";
    const used = Array.from(document.fonts).some((f) => f.status === "loaded" && f.unicodeRange.replaceAll(" ", "") === range.replaceAll(" ", ""));
    return used ? rule.cssText.replace(whole, `url("${await within(new URL(url, base).href)}")`) : "";
  });
  return (await Promise.all(own)).join("\n");
}

/** `copy` looks as `from` does now, wherever it stands. */
function dress(from: Element, copy: Element): void {
  if (!(copy instanceof HTMLElement || copy instanceof SVGElement)) return;
  const look = getComputedStyle(from);
  for (const name of look) copy.style.setProperty(name, look.getPropertyValue(name));
  copy.style.setProperty("animation", "none");
  copy.style.setProperty("transition", "none");
}

export async function wrappedCard(card: HTMLElement, mark: string): Promise<Blob> {
  await document.fonts.ready;
  const { width, height } = card.getBoundingClientRect();
  const copy = card.cloneNode(true);
  if (!(copy instanceof HTMLElement)) throw new Error("The picture couldn’t be made.");
  dress(card, copy);
  const [real, made] = [card.querySelectorAll("*"), copy.querySelectorAll("*")];
  real.forEach((from, i) => { const to = made[i]; if (to !== undefined) dress(from, to); });
  copy.style.setProperty("border-radius", "0");
  copy.style.setProperty("margin", "0");
  for (const b of copy.querySelectorAll("[data-unshared]")) b.remove();
  for (const b of copy.querySelectorAll("[data-mark]")) b.textContent = mark;
  await Promise.all(Array.from(copy.querySelectorAll("img"), async (img) => {
    // One that can't be read is left out, as on the page.
    try { img.src = await within(img.src); } catch { img.remove(); }
  }));
  const style = document.createElement("style");
  style.textContent = await letters();
  copy.prepend(style);
  const size = `width="${String(width)}" height="${String(height)}"`;
  const drawing = `<svg xmlns="http://www.w3.org/2000/svg" ${size} viewBox="0 0 ${String(width)} ${String(height)}"><foreignObject ${size}>${new XMLSerializer().serializeToString(copy)}</foreignObject></svg>`;
  const image = new Image();
  image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(drawing)}`;
  await image.decode();
  const { on, png } = sheet(WIDE, Math.round((WIDE * height) / width));
  on.drawImage(image, 0, 0, WIDE, Math.round((WIDE * height) / width));
  return png();
}
