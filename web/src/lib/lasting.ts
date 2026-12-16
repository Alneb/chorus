// The last answers of the main pages, kept on this device: a page opens with what it showed last time
// while the server is asked (owner, 2026-12-16: pages and covers "take some time to load"). Never read
// by anything that edits. Nothing breaks without it: a browser that refuses storage just waits.
declare const __BUILD__: string;
const NAME = "chorus-answers";
const ANSWERS = "answers";
/** Picture addresses are good for a week at least. */
const DAYS = 6;
/** About 40 MB at most: an album's page is 20 to 60 kB. */
const MOST = 800;

interface Row {
  at: number;
  /** Another build may shape its answers otherwise. */
  build: string;
  value: unknown;
}

/** Whether a kept answer may still be shown. */
export function good(row: Pick<Row, "at" | "build"> | undefined, build: string, now: number): boolean {
  return row?.build === build && now - row.at < DAYS * 86_400_000 && row.at <= now;
}

/** The keys to let go of: those no longer good, then the oldest above `most`. */
export function outdated(rows: readonly (Pick<Row, "at" | "build"> & { key: string })[], build: string, now: number, most = MOST): string[] {
  const fine = rows.filter((r) => good(r, build, now)).sort((a, b) => b.at - a.at);
  const stay = new Set(fine.slice(0, most).map((r) => r.key));
  return rows.filter((r) => !stay.has(r.key)).map((r) => r.key);
}

/** Whose answers: nothing is kept or shown before the login is known. */
let owner: string | undefined;
let opening: Promise<IDBDatabase | undefined> | undefined;

function open(): Promise<IDBDatabase | undefined> {
  opening ??= new Promise((done) => {
    try {
      const ask = indexedDB.open(NAME, 1);
      ask.onupgradeneeded = () => { ask.result.createObjectStore(ANSWERS); };
      ask.onsuccess = () => { done(ask.result); };
      ask.onerror = () => { done(undefined); };
      ask.onblocked = () => { done(undefined); };
    } catch {
      done(undefined);
    }
  });
  return opening;
}

function answerTo<T>(ask: IDBRequest<T>): Promise<T | undefined> {
  return new Promise((done) => {
    ask.onsuccess = () => { done(ask.result); };
    ask.onerror = () => { done(undefined); };
  });
}

async function store(mode: IDBTransactionMode): Promise<IDBObjectStore | undefined> {
  try {
    return (await open())?.transaction(ANSWERS, mode).objectStore(ANSWERS);
  } catch {
    return undefined;
  }
}

/** The answers are this user's from now on; old ones go. */
export async function lastingFor(user: string): Promise<void> {
  owner = user;
  const all = await store("readwrite");
  if (all === undefined) return;
  const rows: (Pick<Row, "at" | "build"> & { key: string })[] = [];
  const cursor = all.openCursor();
  cursor.onsuccess = () => {
    const at = cursor.result;
    if (at !== null) {
      // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- written below
      const row: Row = at.value;
      if (typeof at.key === "string") rows.push({ key: at.key, at: row.at, build: row.build });
      at.continue();
      return;
    }
    for (const key of outdated(rows, __BUILD__, Date.now())) all.delete(key);
  };
}

export function keepLast(key: string, value: unknown): void {
  if (owner === undefined || value === undefined) return;
  const row: Row = { at: Date.now(), build: __BUILD__, value };
  const at = `${owner} ${key}`;
  void store("readwrite").then((all) => {
    try {
      all?.put(row, at);
    } catch {
      // Full, or refused: asked of the server next time.
    }
  });
}

export async function lastOf<T>(key: string): Promise<T | undefined> {
  if (owner === undefined) return undefined;
  const at = `${owner} ${key}`;
  const all = await store("readonly");
  if (all === undefined) return undefined;
  // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the same build wrote it
  const row: (Row & { value: T }) | undefined = await answerTo(all.get(at));
  return row !== undefined && good(row, __BUILD__, Date.now()) ? row.value : undefined;
}

/** On signing out: nothing of the library stays in the browser. */
export async function forgetLasting(): Promise<void> {
  owner = undefined;
  const all = await store("readwrite");
  if (all !== undefined) await answerTo(all.clear());
}
