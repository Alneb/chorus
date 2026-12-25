<script lang="ts">
  // The songs on their way from this computer or phone into the library, and what came of them.
  import { count, size } from "../format";
  import { uploading, type Sending } from "../uploading.svelte";

  const { songs, going, failed, bytes, sent } = $derived(uploading);
  const STATES: Record<Sending["state"], string> = { waiting: "Waiting", sending: "", added: "Added", here: "Already here", failed: "Failed" };
  const percent = (s: Sending): number => Math.floor((s.at / s.file.size) * 100);
  /** Those that need a look first, then what goes on; an album's worth of "Added" is one line. */
  const shown = $derived([...failed, ...going].slice(0, 50));
  const added = $derived(songs.filter((s) => s.state === "added").length);
  const here = $derived(songs.filter((s) => s.state === "here").length);
  const said = $derived([
    going.length > 0 ? `${count(going.length, "song")} left · ${size(sent)} of ${size(bytes)}` : "",
    added > 0 ? `${added.toLocaleString()} added` : "",
    here > 0 ? `${here.toLocaleString()} already here` : "",
    failed.length > 0 ? `${failed.length.toLocaleString()} failed` : "",
  ].filter((x) => x !== "").join(" · "));
</script>

<svelte:window onbeforeunload={(e) => { if (going.length > 0) e.preventDefault(); }} />

{#if songs.length > 0}
  <section class="settings" aria-label="Uploads">
    <div class="head">
      <h2>{going.length > 0 ? "Uploading" : "Uploaded"}</h2>
      {#if failed.length > 0}<button type="button" class="quiet small" onclick={() => { uploading.again(); }}>Try again</button>{/if}
      {#if going.length > 0}<button type="button" class="quiet small" onclick={() => { uploading.stop(); }}>Stop</button>
      {:else}<button type="button" class="quiet small" onclick={() => { uploading.clear(); }}>Clear</button>{/if}
    </div>
    <p class="soft" role="status">{said}</p>
    {#if going.length > 0}<progress max={bytes} value={sent} aria-label="Uploaded so far"></progress>{/if}
    <ul>
      {#each shown as s (s)}
        <li><span class="cut">{s.file.name}</span><small>{s.state === "sending" ? `${String(percent(s))}%` : s.why ?? STATES[s.state]}</small></li>
      {/each}
    </ul>
    {#if failed.length + going.length > shown.length}<p class="soft">and {(failed.length + going.length - shown.length).toLocaleString()} more</p>{/if}
  </section>
{/if}

<style>
  section {
    display: grid;
    gap: 6px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  h2 {
    margin: 0;
    margin-inline-end: auto;
    font-size: var(--size-heading);
    font-weight: 700;
  }
  .soft,
  small {
    color: var(--ink-soft);
  }
  progress {
    width: 100%;
    height: 6px;
    accent-color: var(--accent);
  }
  ul {
    max-height: 40vh;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    min-height: 36px;
    border-bottom: 1px solid var(--line);
  }
  li small {
    text-align: end;
  }
</style>
