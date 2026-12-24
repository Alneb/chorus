<script lang="ts">
  // The tags of each file in a table, to be corrected one by one: what they hold now stands in it, and
  // only what is typed anew is written. A list copied from elsewhere can be pasted down a column.
  import { untrack } from "svelte";
  import { SvelteMap } from "svelte/reactivity";
  import type { Schemas } from "../../api/client";
  import { cell, changed, edits, pasted, shown, type Each, type Tag } from "../../tagTable";
  import { words } from "../../tidy";
  type File = Schemas["FileTagsDto"];
  const { files, tags, typed, onedit }: { files: readonly File[]; tags: readonly Tag[]; typed: SvelteMap<string, string>; onedit: (each: Each[]) => void } = $props();

  const HEADS: Partial<Record<Tag, string>> = { disc_number: "Disc", track_number: "No." };
  const name = (f: File): string => f.path.slice(f.path.lastIndexOf("/") + 1);
  const folder = (f: File | undefined): string => f?.path.slice(0, f.path.lastIndexOf("/")) ?? "";
  /** Of files in several folders each folder is named once: their names are often the same. */
  const apart = $derived(new Set(files.map(folder)).size > 1);
  let table: HTMLTableElement | undefined = $state();

  $effect(() => {
    const each = edits(files, tags, typed);
    untrack(() => { onedit(each); });
  });

  function paste(e: ClipboardEvent, row: number, tag: Tag): void {
    const cells = pasted(e.clipboardData?.getData("text/plain") ?? "", files, tags, { row, tag });
    if (cells === undefined) return;
    e.preventDefault();
    const open = new Set(files.filter((f) => !shut(f)).map((f) => String(f.file)));
    for (const [at, value] of cells) if (open.has(at.slice(0, at.indexOf(" ")))) typed.set(at, value);
  }

  /** Up and down go to the same tag of the next file, as Enter does. */
  function step(e: KeyboardEvent, row: number, tag: Tag): void {
    const by = e.key === "ArrowUp" || (e.key === "Enter" && e.shiftKey) ? -1 : e.key === "ArrowDown" || e.key === "Enter" ? 1 : 0;
    if (by === 0 || e.isComposing) return;
    e.preventDefault();
    for (let to = row + by; to >= 0 && to < files.length; to += by) {
      const next = table?.querySelector<HTMLInputElement>(`[data-cell="${to} ${tag}"]:enabled`);
      if (next !== null && next !== undefined) {
        next.focus();
        next.select();
        return;
      }
    }
  }

  /** Its tags can't be written. */
  const shut = (f: File): boolean => f.note !== null && f.note !== undefined;

  /** 1, 2, 3… down the files, from 1 again in each folder. */
  function number(): void {
    let last: string | undefined;
    let n = 0;
    for (const f of files) {
      n = folder(f) === last ? n + 1 : 1;
      last = folder(f);
      if (!shut(f)) typed.set(cell(f.file, "track_number"), String(n));
    }
  }
</script>

<div class="wide">
  <table bind:this={table}>
    <thead><tr><th scope="col">File</th>{#each tags as t (t)}<th scope="col">{HEADS[t] ?? words(t)}</th>{/each}</tr></thead>
    <tbody>
      {#each files as f, i (f.file)}
        {#if apart && (i === 0 || folder(f) !== folder(files[i - 1]))}<tr><th class="folder" scope="rowgroup" colspan={tags.length + 1}><span>{folder(f)}</span></th></tr>{/if}
        <tr>
          <th scope="row"><span title={f.path}>{name(f)}</span>{#if shut(f)}<small>{f.note}</small>{/if}</th>
          {#each tags as t (t)}
            <td class:changed={changed(f, t, typed)}>
              <input class="field {t}" aria-label="{HEADS[t] ?? words(t)} of {name(f)}" data-cell="{i} {t}" value={typed.get(cell(f.file, t)) ?? shown(f, t)} disabled={shut(f)} oninput={(e) => { typed.set(cell(f.file, t), e.currentTarget.value); }} onpaste={(e) => { paste(e, i, t); }} onkeydown={(e) => { step(e, i, t); }} />
            </td>
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
</div>
<div class="acts">
  <button type="button" class="quiet small" onclick={number}>Number them 1, 2, 3…</button>
  <button type="button" class="quiet small" disabled={typed.size === 0} onclick={() => { typed.clear(); }}>As the files say</button>
</div>

<style>
  .wide {
    overflow-x: auto;
    max-width: 100%;
  }
  table {
    border-collapse: separate;
    border-spacing: 4px;
  }
  th {
    text-align: start;
    font-weight: 600;
  }
  thead th {
    color: var(--ink-soft);
    font-size: 13px;
  }
  tbody th {
    max-width: 200px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 400;
  }
  tbody .folder {
    max-width: none;
    overflow: visible;
    padding-top: 10px;
    color: var(--ink-soft);
  }
  .folder span {
    position: sticky;
    left: 4px;
  }
  small {
    display: block;
    color: var(--ink-soft);
    white-space: normal;
  }
  .field {
    width: 190px;
    height: 38px;
    padding: 0 10px;
  }
  .field:is(.track_number, .disc_number) {
    width: 58px;
  }
  .field.date {
    width: 116px;
  }
  .changed .field {
    border-color: var(--accent);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
</style>
