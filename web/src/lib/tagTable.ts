// The tags of many files as a table: what each cell shows, what was changed in it, and a column of
// text pasted into it. The table itself is ui/tidy/EachTags.svelte.
import type { Schemas } from "./api/client";

export type Tag = Schemas["TagField"];
export type Row = Pick<Schemas["FileTagsDto"], "file" | "tags">;
export type Each = Schemas["TagWriteEach"];

/** Tags that often have several values, typed with a semicolon between them. */
export const MANY: ReadonlySet<Tag> = new Set<Tag>(["genre", "composer", "lyricist", "producer", "arranger", "engineer", "mixer", "dj_mixer", "remixer", "conductor", "label", "catalog_number", "release_type"]);

/** The values in what was typed for a tag; `several`: the file had more than one already. */
export function valuesOf(tag: Tag, text: string, several = false): string[] {
  const parts = MANY.has(tag) || several ? text.split(";") : [text];
  return parts.map((v) => v.trim()).filter((v) => v !== "");
}

const held = (row: Row, tag: Tag): readonly string[] => row.tags.find((t) => t.field === tag)?.values ?? [];

/** What a cell shows before anybody types in it. */
export const shown = (row: Row, tag: Tag): string => held(row, tag).join("; ");

/** The name of a cell among what was typed. */
export const cell = (file: number, tag: Tag): string => `${file} ${tag}`;

/** Whether what was typed in a cell is another value than the file's. */
export function changed(row: Row, tag: Tag, typed: ReadonlyMap<string, string>): boolean {
  const text = typed.get(cell(row.file, tag));
  if (text === undefined) return false;
  const was = held(row, tag);
  const now = valuesOf(tag, text, was.length > 1);
  return now.length !== was.length || now.some((v, i) => v !== was[i]);
}

/** Only the files with a change, and in each only the tags that change. */
export function edits(rows: readonly Row[], tags: readonly Tag[], typed: ReadonlyMap<string, string>): Each[] {
  return rows.flatMap((row): Each[] => {
    const set = tags.filter((t) => changed(row, t, typed)).map((field) => ({ field, values: valuesOf(field, typed.get(cell(row.file, field)) ?? "", held(row, field).length > 1) }));
    return set.length === 0 ? [] : [{ file: row.file, set }];
  });
}

/** Text pasted into a cell: its lines go down the rows and its tabs across the columns, as from a
    spreadsheet. One line without a tab is no table: `undefined`, and it is pasted as usual. */
export function pasted(text: string, rows: readonly Row[], tags: readonly Tag[], from: { row: number; tag: Tag }): [string, string][] | undefined {
  const lines = text.replace(/\r\n?/g, "\n").replace(/\n+$/, "").split("\n").map((l) => l.split("\t"));
  if (lines.length === 1 && lines[0]?.length === 1) return undefined;
  const column = tags.indexOf(from.tag);
  return lines.flatMap((values, down) => {
    const row = rows[from.row + down];
    return row === undefined ? [] : values.flatMap((v, across): [string, string][] => {
      const tag = tags[column + across];
      return tag === undefined ? [] : [[cell(row.file, tag), v.trim()]];
    });
  });
}
