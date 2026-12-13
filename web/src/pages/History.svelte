<script lang="ts">
  import { api, type Schemas } from "../lib/api/client";
  import { must, recentListens, recording } from "../lib/data";
  import { count } from "../lib/format";
  import { days } from "../lib/listening";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  type Listen = Schemas["ListenDto"];

  let older: Listen[] = $state.raw([]);
  let end = $state(false);

  async function more(before: number): Promise<void> {
    const next = must(await api.GET("/api/listens", { params: { query: { before, limit: 200 } } }));
    older = [...older, ...next];
    end = next.length === 0;
  }

  async function play(id: Schemas["RecordingUid"]): Promise<void> {
    const track = (await recording(id)).appearances[0]?.track;
    if (track === undefined) notices.say("That song is no longer in your library.");
    else player.play({ kind: "tracks" }, [track]);
  }
</script>

<PageHead title="History">
  {#snippet acts()}<a class="quiet" href="/marks">What you loved and rated</a>{/snippet}
</PageHead>
{#key changes.history}
  <Load load={recentListens}>
    {#snippet children(newest)}
      {@const all = [...newest, ...older]}
      {#each days(all) as [name, listens] (name)}
        <section>
          <h2>{name} <small>{count(listens.length, "song")}</small></h2>
          <ol>
            {#each listens as l (l.id)}
              {@const id = l.recording}
              <li>
                <small class="figures">{new Date(l.at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}</small>
                {#if id === null || id === undefined}
                  <span class="cut">{l.title}</span>
                {:else}
                  <button type="button" class="cut" onclick={() => { notices.attempt(play(id)); }}>{l.title}</button>
                {/if}
                <span class="soft cut">{l.artist}</span>
                <span class="soft cut album">{l.release ?? ""}</span>
              </li>
            {/each}
          </ol>
        </section>
      {:else}
        <p>Songs you play show up here.</p>
      {/each}
      {@const last = all.at(-1)}
      {#if last !== undefined && !end}
        <p><button type="button" class="quiet" onclick={() => { notices.attempt(more(last.at)); }}>Show older</button></p>
      {/if}
    {/snippet}
  </Load>
{/key}

<style>
  section,
  p {
    padding: 8px 28px 18px;
  }
  li {
    display: grid;
    grid-template-columns: 52px minmax(0, 2fr) minmax(0, 1.4fr) minmax(0, 1.4fr);
    gap: 14px;
    align-items: center;
    min-height: 38px;
    margin: 0 -10px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  li:hover {
    background: var(--hover);
  }
  button.cut {
    max-width: 100%;
    font-weight: 700;
  }
  button.cut:hover {
    text-decoration: underline;
  }
  .soft {
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    section,
    p {
      padding-inline: 18px;
    }
    li {
      grid-template-columns: 46px 1fr 1fr;
    }
    .album {
      display: none;
    }
  }
</style>
