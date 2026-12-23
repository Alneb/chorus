// An artist's albums as one list: the library's and, marked, those that are elsewhere.
import type { Schemas } from "./api/client";
import type { Album, Group } from "./data";
import type { FoundCard } from "./found";

interface Row { title: string; note: string; year: number | null; added: number | null; shelf: Shelf }
export type Mine = Pick<Album, "id" | "name" | "artist" | "cover_url"> & Row;
export type Elsewhere = FoundCard & Row;

export const SHELVES = ["Albums", "Singles and EPs", "Live, compilations and more"] as const;
export type Shelf = (typeof SHELVES)[number];

/** A live album or a compilation is not one of the artist's studio albums. */
function shelf(g: Group): Shelf {
  if (g.secondary_types.length > 0 || g.primary_type === "broadcast" || g.primary_type === "other") return SHELVES[2];
  return g.primary_type === "single" || g.primary_type === "ep" ? SHELVES[1] : SHELVES[0];
}

export function mine(groups: readonly Group[]): Mine[] {
  return groups.filter((g) => g.owned === true).flatMap((g) => {
    const edition = g.default_edition;
    if (edition === null || edition === undefined) return [];
    return [{
      id: edition, name: g.title, title: g.title, note: "", artist: g.credit.map((c) => c.credited_as + c.join).join(""),
      cover_url: g.cover_url ?? null, year: g.first_year ?? null, added: g.added_at ?? null, shelf: shelf(g),
    }];
  });
}

const kindOf = (a: Schemas["AlbumCardDto"]): Shelf => {
  const kind = a.album_type ?? "album";
  return kind === "single" || kind === "ep" ? SHELVES[1] : kind === "album" ? SHELVES[0] : SHELVES[2];
};

/** What "all their albums" still lacks: those with no file here, without live albums and compilations. */
export const wanted = (albums: readonly Schemas["AlbumCardDto"][]): Schemas["AlbumCardDto"][] => albums.filter((a) => a.held === 0 && kindOf(a) !== SHELVES[2]);

/** The artist's albums with no file here, from everywhere chorus knows them. */
export function others(albums: readonly Schemas["AlbumCardDto"][]): Elsewhere[] {
  return albums.filter((a) => a.held === 0).map((a) => {
    const year = Number(a.date?.slice(0, 4) ?? "");
    return {
      to: a.ours === null || a.ours === undefined ? ({ page: "found", what: "album", at: a.at } as const) : ({ page: "album", id: a.ours } as const),
      title: a.title, note: a.date?.slice(0, 4) ?? "", cover: a.cover_url, year: year > 0 ? year : null, added: null,
      shelf: kindOf(a),
    };
  });
}
