// Folders that imports made for no good reason, and which sensible ones their playlists belong in.
/** What is asked of a folder and of a playlist here. */
interface In<F> {
  id: F;
  name: string;
  parent?: F | null;
}
interface Listed<F, P> {
  id: P;
  folder?: F | null;
}

/** The folder and those it is in, the outermost first. */
export function pathTo<F, A extends In<F>>(folders: readonly A[], id: F): A[] {
  const f = folders.find((x) => x.id === id);
  if (f === undefined) return [];
  return f.parent === null || f.parent === undefined ? [f] : [...pathTo<F, A>(folders, f.parent), f];
}

/** Where a playlist in the folder at this path belongs: the import's rule (`folders_of` in import.rs). */
export function sensible(path: readonly string[]): string[] {
  const kept = path.filter((n) => n.toLowerCase() !== "imports");
  return kept[0]?.toLowerCase().startsWith("listenbrainz") === true ? ["ListenBrainz"] : kept;
}

export interface Tidying<F, P> {
  moves: { list: P; to: string[] }[];
  /** The folders this leaves without a use, the innermost first. */
  gone: F[];
}

/** What tidying would do; nothing where every folder is sensible already. */
export function tidying<F, P>(folders: readonly In<F>[], lists: readonly Listed<F, P>[]): Tidying<F, P> {
  const paths = new Map(folders.map((f) => [f.id, pathTo<F, In<F>>(folders, f.id).map((x) => x.name)]));
  const odd = new Map([...paths].filter(([, path]) => sensible(path).join("\n") !== path.join("\n")));
  return {
    moves: lists.flatMap((p) => {
      const path = p.folder === null || p.folder === undefined ? undefined : odd.get(p.folder);
      return path === undefined ? [] : [{ list: p.id, to: sensible(path) }];
    }),
    gone: [...odd].toSorted(([, a], [, b]) => b.length - a.length).map(([id]) => id),
  };
}
