// How the songs an album lacks are told: by name where one is known, else by number, runs together.
import type { Schemas } from "./api/client";
type Hole = Pick<Schemas["HoleDto"], "disc" | "number" | "title">;

/** As many as fit two lines; the album's page has them all. */
const SAID = 6;

export function missingSaid(holes: readonly Hole[]): string {
  const discs = new Set(holes.map((h) => h.disc)).size > 1 || holes.some((h) => h.disc > 1);
  const parts: { disc: number; from: number; to: number; title?: string }[] = [];
  for (const h of holes) {
    const last = parts.at(-1);
    const title = h.title ?? "";
    if (title !== "") parts.push({ disc: h.disc, from: h.number, to: h.number, title });
    else if (last !== undefined && last.title === undefined && last.disc === h.disc && last.to === h.number - 1) last.to = h.number;
    else parts.push({ disc: h.disc, from: h.number, to: h.number });
  }
  const said = parts.map((p) => `${p.from === p.to ? String(p.from) : `${String(p.from)} to ${String(p.to)}`}${p.title === undefined ? "" : ` “${p.title}”`}${discs ? ` (disc ${String(p.disc)})` : ""}`);
  const more = said.length - SAID;
  return more > 0 ? `${said.slice(0, SAID).join(", ")} and ${String(more)} more` : said.join(", ");
}
