<script lang="ts">
  // What was written into the files, and taking it back.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import Load from "../Load.svelte";
  import { untilOver } from "../../follow";
  import { onDestroy } from "svelte";
  type Write = Schemas["TagWriteDto"];
  let writes: Write[] = $state.raw([]);
  let gone = false;
  onDestroy(() => { gone = true; });
  const load = async (): Promise<void> => { writes = must(await api.GET("/api/tag-writes")); };
  /** Taking one back is a write too, but what it took back says so. */
  const shown = $derived(writes.filter((w) => w.done > 0 && (w.undoes === null || w.undoes === undefined)));
  /** The folder its files are in, which is the album's. */
  const folder = (w: Write): string => w.first?.split("/").at(-2) ?? w.first ?? "";
  const back = (w: Write): boolean => w.undone_by !== null && w.undone_by !== undefined;

  async function undo(w: Write): Promise<void> {
    let it = must(await api.POST("/api/tag-writes/{id}/undo", { params: { path: { id: w.id } } }));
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
            {#if !back(w) && w.state !== "running"}<button type="button" class="quiet small" onclick={() => { notices.attempt(undo(w)); }}>Take it back</button>{/if}</li>
        {/each}
      </ul>
    </fieldset>
  {/if}
</Load>
