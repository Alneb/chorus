<script lang="ts">
  // What was written into the files, and taking it back.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import Load from "../Load.svelte";
  import { untilOver } from "../../follow";
  import { onDestroy } from "svelte";
  import WrittenFiles from "./WrittenFiles.svelte";
  type Write = Schemas["TagWriteDto"];
  let writes: Write[] = $state.raw([]);
  /** The write whose files are shown. */
  let open: string | undefined = $state();
  let gone = false;
  onDestroy(() => { gone = true; });
  const load = async (): Promise<void> => { writes = must(await api.GET("/api/tag-writes")); };
  /** Taking one back is a write too, but what it took back says so. */
  const shown = $derived(writes.filter((w) => w.done > 0 && (w.undoes === null || w.undoes === undefined)));
  /** The folder its files are in, which is the album's. */
  const folder = (w: Write): string => w.first?.split("/").at(-2) ?? w.first ?? "";
  const back = (w: Write): boolean => w.undone_by !== null && w.undone_by !== undefined;

  /** All of it, or only these of its files. */
  async function undo(w: Write, files?: number[]): Promise<void> {
    const of = { params: { path: { id: w.id } } };
    let it = must(files === undefined ? await api.POST("/api/tag-writes/{id}/undo", of) : await api.POST("/api/tag-writes/{id}/undo-files", { ...of, body: { files } }));
    notices.say("Taking it back");
    await load();
    const path = { id: it.id };
    await untilOver(async () => { it = must(await api.GET("/api/tag-writes/{id}", { params: { path } })).write; return it.state !== "running"; }, () => gone, 700);
    if (gone) return;
    notices.say(it.failed > 0 ? `Taken back in ${count(it.done, "file")}; ${count(it.failed, "file")} couldn’t be written. Take it back again to try the rest.` : `Taken back in ${count(it.done, "file")}`);
    await load();
  }
</script>

<Load {load}>
  {#if shown.length > 0}
    <fieldset><legend>Written into files</legend>
      <ul>
        {#each shown as w (w.id)}
          <li><span class="what"><span>{folder(w)}</span><small>Tags of {count(w.done, "file")}, {ago(w.created_at)}{back(w) ? ", taken back" : ""}</small></span>
            {#if !back(w) && w.state !== "running"}
              {#if w.done > 1}<button type="button" class="quiet small" aria-expanded={open === w.id} onclick={() => { open = open === w.id ? undefined : w.id; }}>Choose files</button>{/if}
              <button type="button" class="quiet small" onclick={() => { notices.attempt(undo(w)); }}>Take it back</button>
            {/if}</li>
          {#if open === w.id && !back(w)}<li class="files"><WrittenFiles id={w.id} take={(files) => undo(w, files)} /></li>{/if}
        {/each}
      </ul>
    </fieldset>
  {/if}
</Load>

<style>
  .files {
    display: block;
  }
</style>
