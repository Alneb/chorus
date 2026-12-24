// Correcting one song, album, edition, artist or genre: what can be set of it, and setting it.
import { api, type Schemas } from "./api/client";
import { copies, edition, group, must, profile, recording } from "./data";
import { credits, genreOf, type Ref } from "./tidy";

export interface Field {
  key: string;
  label: string;
  now: string;
  /** A choice of these instead of free text. */
  of?: readonly string[];
  hint?: string;
}

export interface Editing { title: string; artist: string; fields: Field[]; editions: Schemas["EditionDto"][]; pinned: string | undefined; media: Schemas["MediumDto"][]; appearances: Schemas["AppearanceDto"][]; copies: Schemas["CopyDto"][]; hidden: boolean; albums: Schemas["ReleaseGroupDto"][]; relations: Schemas["RelationDto"][] }

const VERSIONS = ["original", "live", "edit", "remix", "cover", "demo", "re_recording", "acoustic", "instrumental", "a_cappella", "karaoke", "dj_mix", "other"] as const;
const TYPES = ["album", "single", "ep", "broadcast", "other"] as const;
const STATUSES = ["official", "promotion", "bootleg", "pseudo", "withdrawn", "expunged", "cancelled"] as const;
const ARTISTS = ["person", "group", "orchestra", "choir", "character", "other"] as const;

const credited = (c: readonly Schemas["CreditPartDto"][]): string => c.map((p) => p.credited_as + p.join).join("");
const genresField = (now: readonly string[]): Field => ({ key: "genres", label: "Genres, with ; between", now: now.join("; "), hint: "Empty: from the sources" });
/** What a form's text says of genres and artists, as the server takes it. */
const taken = (body: Record<string, unknown>): Record<string, unknown> => ({
  ...body,
  ...(typeof body["genres"] === "string" ? { genres: body["genres"].split(";").map((g) => g.trim()).filter((g) => g !== "") } : {}),
  ...(typeof body["artists"] === "string" ? { artists: credits(body["artists"]) } : {}),
});
const none = { editions: [], pinned: undefined, media: [], appearances: [], copies: [], hidden: false, albums: [], relations: [] };

export async function editing(it: Ref): Promise<Editing> {
  switch (it.kind) {
    case "recording": {
      const [r, files, g] = await Promise.all([recording(it.id), copies(it.id), api.GET("/api/library/recordings/{id}/genres", { params: { path: { id: it.id } } }).then(must)]);
      return { ...none, title: r.title, artist: credited(r.credit), appearances: r.appearances, copies: files, hidden: r.hidden ?? false,
        fields: [{ key: "title", label: "Title", now: r.title }, { key: "version", label: "Version", now: r.version ?? "", of: VERSIONS }, genresField(g.genres)] };
    }
    case "release": {
      const { edition: e, media } = await edition(it.id);
      return { ...none, title: e.title, artist: credited(e.credit), media, fields: [
        { key: "title", label: "Title", now: e.title }, { key: "date", label: "Date", now: e.date ?? "", hint: "2007-10-29, or only 2007" }, { key: "country", label: "Country", now: e.country ?? "", hint: "GB" },
        { key: "barcode", label: "Barcode", now: e.barcode ?? "" }, { key: "status", label: "Status", now: e.status ?? "", of: STATUSES }] };
    }
    case "release_group": {
      const [g, said] = await Promise.all([group(it.id), api.GET("/api/library/release-groups/{id}/genres", { params: { path: { id: it.id } } }).then(must)]);
      return { ...none, title: g.group.title, artist: credited(g.group.credit), editions: g.editions, pinned: g.group.default_edition ?? undefined, fields: [
        { key: "title", label: "Title", now: g.group.title }, { key: "artists", label: "By", now: g.group.credit.map((c) => c.credited_as).join("; "), hint: "One; another" }, { key: "primary_type", label: "Kind", now: g.group.primary_type ?? "", of: TYPES }, genresField(said.genres)] };
    }
    case "genre": {
      const g = await genreOf(it.id);
      return { ...none, title: g.name, artist: "", hidden: g.hidden, fields: [{ key: "name", label: "Name", now: g.name }] };
    }
    case "artist": {
      const a = await profile(it.id);
      return { ...none, title: a.name, artist: a.name, relations: a.relations, albums: a.groups.filter((g) => g.credit.some((c) => c.artist === it.id)), fields: [
        { key: "name", label: "Name", now: a.name }, { key: "sort_name", label: "Sorted as", now: a.sort_name ?? "", hint: "Beatles, The" },
        { key: "disambiguation", label: "Which one", now: a.disambiguation ?? "", hint: "US grunge band" }, { key: "kind", label: "Kind", now: a.kind ?? "", of: ARTISTS },
        genresField(a.genres ?? [])] };
    }
  }
}

/** Take changes back, the last one first. */
async function undoAll(events: readonly Schemas["EventDto"][]): Promise<void> {
  for (const { id } of [...events].reverse()) must(await api.POST("/api/history/{id}/undo", { params: { path: { id } } }));
}

/** An album is called what its first edition is called; the others of that name follow, whichever is shown first later. */
async function renameAlbum(id: Schemas["ReleaseGroupUid"], title: string): Promise<void> {
  const { group: g, editions } = await group(id);
  for (const x of editions.filter((x) => x.id === g.default_edition || x.title === g.title)) {
    must(await api.PATCH("/api/library/releases/{id}", { params: { path: { id: x.id } }, body: { title } }));
  }
}

/** Answers how to take it back at once, where the server tells which changes it made. */
export async function saveEdit(of: Ref, typed: Record<string, unknown>): Promise<(() => Promise<void>) | undefined> {
  const body = taken(typed);
  switch (of.kind) {
    case "recording": must(await api.PATCH("/api/library/recordings/{id}", { params: { path: { id: of.id } }, body })); break;
    case "release": must(await api.PATCH("/api/library/releases/{id}", { params: { path: { id: of.id } }, body })); break;
    case "release_group": {
      const { title, ...rest } = body;
      if (typeof title === "string") await renameAlbum(of.id, title);
      if (Object.keys(rest).length === 0) break;
      must(await api.PATCH("/api/library/release-groups/{id}", { params: { path: { id: of.id } }, body: rest }));
      break;
    }
    case "artist": must(await api.PATCH("/api/library/artists/{id}", { params: { path: { id: of.id } }, body })); break;
    case "genre": {
      const events = must(await api.PATCH("/api/genres/{id}", { params: { path: { id: of.id } }, body }));
      return () => undoAll(events);
    }
  }
  return undefined;
}
