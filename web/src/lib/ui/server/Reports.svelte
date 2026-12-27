<script lang="ts">
  // What went wrong, told by the apps and the server themselves or written by somebody.
  import { api, type Schemas } from "../../api/client";
  import { must, mustBeDone } from "../../data";
  import { day } from "../../format";
  import { notices } from "../../notices.svelte";
  import Again from "../Again.svelte";
  import Load from "../Load.svelte";
  let all: Schemas["ReportDto"][] = $state.raw([]);
  let finished = $state(false);
  const load = async (): Promise<void> => {
    all = must(await api.GET("/api/admin/reports"));
  };
  const shown = $derived(all.filter((r) => finished || r.done_at === null || r.done_at === undefined));
  const when = (at: number): string => `${day(at)} ${new Date(at).toLocaleTimeString()}`;
  async function done(report: number): Promise<void> {
    mustBeDone(await api.POST("/api/admin/reports/{report}/done", { params: { path: { report } } }));
    await load();
  }
</script>

<fieldset>
  <legend>Reported problems</legend>
  <label class="choice"><input type="checkbox" bind:checked={finished} /> Also those dealt with</label>
  <Load {load}>
    <ul>
      {#each shown as r (r.id)}
        <li>
          <span class="what">
            <span class="said">{#if r.kind === "person"}<b>{r.user ?? "Somebody"} wrote</b> {/if}{r.what}{r.times > 1 ? ` (${String(r.times)} times)` : ""}</span>
            <small>{when(r.last_at)} · {r.app}{r.user !== null && r.user !== undefined && r.kind === "auto" ? ` · ${r.user}` : ""}</small>
            {#if r.detail !== "" || r.server !== ""}
              <details>
                <summary>What happened before</summary>
                {#if r.detail !== ""}<pre>{r.detail}</pre>{/if}
                {#if r.server !== ""}<b>On the server</b><pre>{r.server}</pre>{/if}
              </details>
            {/if}
          </span>
          {#if r.done_at === null || r.done_at === undefined}<button type="button" class="quiet" onclick={() => { notices.attempt(done(r.id)); }}>Dealt with</button>{/if}
        </li>
      {:else}
        <li><small>Nobody reported anything.</small></li>
      {/each}
    </ul>
    <Again {load} />
  </Load>
</fieldset>

<style>
  .said {
    white-space: pre-line;
  }
  small,
  pre {
    overflow-wrap: anywhere;
  }
  summary {
    padding: 8px 0;
    cursor: pointer;
  }
  pre {
    max-height: 40vh;
    margin: 6px 0 12px;
    overflow: auto;
    font-size: 12px;
    white-space: pre-wrap;
  }
</style>
