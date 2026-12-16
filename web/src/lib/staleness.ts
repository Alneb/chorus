// Which kept answers a change on the server makes stale. Pure, so it is tested without a browser.

/** What the sync stream said changed: everything (a reset, a deletion), or these ids were
    changed. Background work (lyrics, loudness, pictures, links) updates song after song for
    hours; dropping every kept answer for each made every page ask again, the provider-backed
    ones (versions, an artist's whole discography) included. */
export type Changed =
  | { readonly all: true }
  /** `files`: nothing but songs' files changed (measured, linked, fetched lyrics for), so no list
      gained or lost a row. */
  | { readonly all: false; readonly ids: ReadonlySet<string>; readonly files?: boolean };
export const EVERYTHING: Changed = { all: true };

const UID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Every id anywhere in an answer: by shape, so no list of fields can fall behind the API. */
export function idsIn(value: unknown, into = new Set<string>()): Set<string> {
  if (typeof value === "string") {
    if (UID.test(value)) into.add(value.toLowerCase());
  } else if (Array.isArray(value)) {
    for (const v of value) idsIn(v, into);
  } else if (typeof value === "object" && value !== null) {
    for (const v of Object.values(value)) idsIn(v, into);
  }
  return into;
}

/** Whether a kept answer is out of date after `changed`. A listing (the newest albums, the
    genres) may gain rows it never showed, so any update drops it, unless only files changed; a page drops only when it
    shows one of the ids, or is still being asked (its ids are not known yet). */
export function stale(key: string, shows: ReadonlySet<string> | undefined, listing: boolean, changed: Changed): boolean {
  if (changed.all || shows === undefined) return true;
  if (listing && changed.files !== true) return true;
  if (changed.ids.has(key.toLowerCase())) return true;
  for (const id of changed.ids) if (shows.has(id)) return true;
  return false;
}

/** A change the sync stream reports, as far as the library's pages care. */
export interface SyncChange {
  entity: string;
  op?: string;
  id?: string | number;
  recording?: string;
}

/** What a page of changes means for the library's kept answers: `undefined` when nothing of the
    library changed; every answer when the log was reset or the rules of which copy plays changed;
    else the ids that changed or are gone (an album, an artist, a song, its files or streams), so only
    the lists and the answers showing them are asked again. */
export function libraryChange(page: readonly SyncChange[], reset: boolean): Changed | undefined {
  if (reset) return { all: true };
  const ids = new Set<string>();
  let any = false;
  let files = true;
  for (const c of page) {
    switch (c.entity) {
      case "artist":
      case "release":
      case "recording":
        any = true;
        files = false;
        if (typeof c.id !== "string") return { all: true };
        ids.add(c.id.toLowerCase());
        break;
      case "assets":
      case "copy_pin":
        any = true;
        if (c.recording === undefined) return { all: true };
        ids.add(c.recording.toLowerCase());
        break;
      case "copy_rules":
        return { all: true };
    }
  }
  return any ? { all: false, ids, files } : undefined;
}

/** Two changes as one, told together. */
export function merged(a: Changed | undefined, b: Changed): Changed {
  if (a === undefined) return b;
  if (a.all || b.all) return EVERYTHING;
  return { all: false, ids: new Set([...a.ids, ...b.ids]), files: a.files === true && b.files === true };
}
