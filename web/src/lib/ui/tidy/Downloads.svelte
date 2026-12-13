<script lang="ts">
  // Streamed songs on their way into the library.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must, mustBeDone } from "../../data";
  import { download, STATES } from "../../downloads";
  import { notices } from "../../notices.svelte";
  import { href } from "../../router.svelte";
  import Load from "../Load.svelte";
  type Row = Schemas["DownloadDto"];
  let turn = $state(0);

  async function forget(d: Row): Promise<void> {
    mustBeDone(await api.DELETE("/api/downloads/{id}", { params: { path: { id: d.recording } } }));
    turn++;
  }
  async function again(d: Row): Promise<void> {
    if (d.track !== null && d.track !== undefined) await download([d.track]);
    turn++;
  }
</script>

<p>“Download” in a streamed song’s menu brings its file here, into the folder Downloads.</p>
<Load on={[turn, changes.library]} load={async () => must(await api.GET("/api/downloads"))}>
  {#snippet children(all)}
    {#if all.read_only}<p role="status">The music folder is read-only, so downloads wait. An administrator can change that under Server.</p>{/if}
    <ul>
      {#each all.items as d (d.recording)}
        <li>
          <span class="what"><a href={href({ page: "song", id: d.recording })}><b>{d.track?.title ?? "A song that is gone"}</b></a><small>{[d.track?.artist ?? "", STATES[d.state], d.reason ?? ""].filter((x) => x !== "").join(" · ")}</small></span>
          {#if d.state === "failed" && d.track}<button type="button" class="quiet" onclick={() => { notices.attempt(again(d)); }}>Try again</button>{/if}
          <button type="button" class="quiet" onclick={() => { notices.attempt(forget(d)); }}>{d.state === "waiting" ? "Cancel" : "Remove from this list"}</button>
        </li>
      {/each}
    </ul>
  {/snippet}
</Load>
