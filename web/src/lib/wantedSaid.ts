import type { Schemas } from "./api/client";

/** What a row says under its name: what is left to get. */
export function saidOf(a: Pick<Schemas["WantedAlbumDto"], "got" | "better" | "have" | "songs" | "date">, today: string): string {
  if (a.got) return "Here now";
  if (a.better) return "In better quality";
  if (a.have > 0) return a.songs === null || a.songs === undefined ? `${String(a.have)} here` : `${String(a.have)} of ${String(a.songs)} songs here`;
  return typeof a.date === "string" && a.date.length === today.length && a.date > today ? `Out on ${a.date}` : "";
}
