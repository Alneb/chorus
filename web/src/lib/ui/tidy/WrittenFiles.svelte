<script lang="ts">
  // The files of one tag write, to take it back in some of them only.
  import { SvelteSet } from "svelte/reactivity";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import Load from "../Load.svelte";
  type File = Schemas["TagWriteFileDto"];
  const { id, take }: { id: string; /** Takes these back, and is over when that is. */ take: (files: number[]) => Promise<void> } = $props();

  let files: File[] = $state.raw([]);
  let next: number | null | undefined = $state();
  let busy = $state(false);
  const chosen = new SvelteSet<number>();
  /** Only what was written can go back. */
  const written = $derived(files.filter((f) => f.state === "done"));
  const name = (path: string): string => path.slice(path.lastIndexOf("/") + 1);

  async function page(after?: number): Promise<void> {
    const got = must(await api.GET("/api/tag-writes/{id}", { params: { path: { id }, query: after === undefined ? {} : { after } } }));
    files = after === undefined ? got.files : [...files, ...got.files];
    next = got.next;
  }

  async function go(): Promise<void> {
    busy = true;
    try {
      await take([...chosen]);
      chosen.clear();
      await page();
    } finally {
      busy = false;
    }
  }
</script>

<Load load={() => page()}>
  <div class="files">
    {#each written as f (f.seq)}
      <label class="choice"><input type="checkbox" disabled={f.taken_back || busy} checked={chosen.has(f.seq)} onchange={(e) => { if (e.currentTarget.checked) chosen.add(f.seq); else chosen.delete(f.seq); }} /><span title={f.path}>{name(f.path)}{f.taken_back ? " (taken back)" : ""}</span></label>
    {/each}
  </div>
  {#if next !== null && next !== undefined}{@const after = next}<button type="button" class="quiet" onclick={() => { notices.attempt(page(after)); }}>Show more</button>{/if}
  <button type="button" class="quiet" disabled={busy || chosen.size === 0} onclick={() => { notices.attempt(go()); }}>{busy ? "Taking it back…" : chosen.size === 0 ? "Take back the chosen files" : `Take back ${count(chosen.size, "file")}`}</button>
</Load>

<style>
  .files {
    overflow-wrap: anywhere;
  }
</style>
