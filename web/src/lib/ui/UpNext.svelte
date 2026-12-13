<script lang="ts">
  // What plays after this song: first what the user queued, then the rest of the list.
  import type { Schemas } from "../api/client";
  import { track as fetchTrack, type Track } from "../data";
  import { clock, count } from "../format";
  import { player, type EntryId } from "../player";
  import { queueItems, songMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let room = $state(30);
  /** Songs drop before another one the user queued; the list's own order stays as it is. */
  let dragged: EntryId | undefined = $state();
  let over: EntryId | undefined = $state();
  const mine = $derived(player.queued.slice(0, room));
  const rest = $derived(player.following.slice(0, room - mine.length));
  const rows = $derived([...mine, ...rest]);
  const left = $derived(player.queued.length + player.following.length);
  let known: Map<string, Track> = $state.raw(new Map());

  $effect(() => {
    const wanted = rows;
    let current = true;
    void Promise.all(wanted.map((e) => fetchTrack(e.track).catch(() => undefined))).then((all) => {
      if (current) known = new Map(all.flatMap((t) => (t === undefined ? [] : [[t.id, t] as const])));
    });
    return () => {
      current = false;
    };
  });
</script>

{#snippet row(e: Schemas["Entry"])}
  {@const t = known.get(e.track)}
  {@const own = player.queued.some((q) => q.id === e.id)}
  <li
    draggable="true"
    class:over={over === e.id}
    ondragstart={(ev) => { dragged = e.id; ev.dataTransfer?.setData("text/plain", t?.title ?? ""); }}
    ondragend={() => { dragged = over = undefined; }}
    ondragover={(ev) => { if (own && dragged !== undefined && dragged !== e.id) { ev.preventDefault(); over = e.id; } }}
    ondragleave={() => { over = undefined; }}
    ondrop={(ev) => { ev.preventDefault(); if (dragged !== undefined) player.move(dragged, e.id); }}
  >
    <button type="button" class="song" onclick={() => { player.jump(e.id); }} disabled={t === undefined}>
      <span class="pic"><Cover url={t?.cover_url} name={t?.album ?? " "} size={40} /></span>
      <span><b class="cut">{t?.title ?? "…"}</b><small class="cut">{t?.artist ?? ""}</small></span>
      <small class="figures">{clock(t?.duration_ms)}</small>
    </button>
    {#if t !== undefined}
      <button
        type="button"
        class="round"
        aria-label="More about {t.title}"
        onclick={(ev) => { songMenu(ev, [t], queueItems(e)); }}
      >
        <Icon name="more" />
      </button>
    {/if}
  </li>
{/snippet}

{#if left === 0}
  <p><small>Nothing after this song.</small></p>
{:else}
  <p><small>{count(left, "song")} to come</small></p>
  {#if mine.length > 0}
    <h3>In your queue <button type="button" onclick={player.clearQueued}>Clear</button></h3>
    <ol>{#each mine as e (e.id)}{@render row(e)}{/each}</ol>
    {#if rest.length > 0}<h3>After that</h3>{/if}
  {/if}
  <ol>{#each rest as e (e.id)}{@render row(e)}{/each}</ol>
  {#if left > room}
    <button type="button" class="quiet" onclick={() => (room += 50)}>Show more</button>
  {/if}
{/if}

<style>
  h3 {
    margin: 12px 0 4px;
    font-size: var(--size-small);
    font-weight: 700;
    color: var(--ink-soft);
  }
  p {
    margin-bottom: 4px;
  }
  li {
    display: flex;
    align-items: center;
    margin: 0 -8px;
    border-radius: var(--radius-control);
  }
  h3 button {
    margin-inline-start: 10px;
    font-weight: 600;
    text-decoration: underline;
  }
  .over {
    box-shadow: 0 -2px 0 var(--accent);
  }
  li:hover {
    background: var(--hover);
  }
  .song {
    flex: 1;
    display: grid;
    grid-template-columns: 40px 1fr auto;
    gap: 11px;
    align-items: center;
    padding: 5px 0 5px 8px;
  }
  .song:disabled {
    opacity: 1;
  }
  .pic {
    --cover-radius: 6px;
  }
  .round {
    width: 34px;
  }
  .quiet {
    margin-top: 10px;
    min-height: 38px;
  }
</style>
