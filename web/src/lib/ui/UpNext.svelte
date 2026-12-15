<script lang="ts">
  // What plays after this song: first what the user queued, then the rest of the list.
  import type { Schemas } from "../api/client";
  import { track as fetchTrack, type Track } from "../data";
  import { clock, count } from "../format";
  import { player, type EntryId } from "../player";
  import type { Place } from "../actions/model";
  import { openMenu } from "./actions";
  import { drag, songDrop } from "./drag.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import { onLink } from "./links";
  import SongNames from "./SongNames.svelte";

  let room = $state(30);
  /** Songs drop before another one the user queued; the list's own order stays as it is. */
  let dragged: EntryId | undefined = $state();
  let over: EntryId | undefined = $state();
  const mine = $derived(player.queued.slice(0, room));
  const rest = $derived(player.following.slice(0, room - mine.length));
  /** What played before this song, shown when asked for. */
  let back = $state(false);
  const before = $derived(back ? player.played : []);
  const rows = $derived([...before, ...mine, ...rest]);
  const left = $derived(player.queued.length + player.following.length);
  let known: Map<string, Track> = $state.raw(new Map());

  /** Where an entry is: among what the user queued (it can move there) or the list's own rest. */
  function placeOf(e: Schemas["Entry"]): Place {
    const at = player.queued.findIndex((q) => q.id === e.id);
    if (at < 0) return { in: "queue", entry: e.id, queued: false };
    const up = at > 0 ? player.queued[at - 1]?.id : undefined;
    const down = at < player.queued.length - 1 ? (player.queued[at + 2]?.id ?? null) : undefined;
    return { in: "queue", entry: e.id, queued: true, ...(up === undefined ? {} : { up }), ...(down === undefined ? {} : { down }) };
  }

  function more(ev: MouseEvent, e: Schemas["Entry"], t: Track): void {
    openMenu(ev, { kind: "songs", tracks: [t], place: placeOf(e), start: () => { player.jump(e.id); } });
  }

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

{#snippet earlier(e: Schemas["Entry"])}
  {@const t = known.get(e.track)}
  <li class="earlier" oncontextmenu={(ev) => { if (t !== undefined) openMenu(ev, { kind: "songs", tracks: [t], place: { in: "list" }, start: () => { player.jump(e.id); } }); }}>
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <span class="song" onclick={(ev) => { if (t !== undefined && !onLink(ev)) player.jump(e.id); }}>
      <button type="button" class="pic" aria-label="Play {t?.title ?? ''} again" disabled={t === undefined} onclick={(ev) => { ev.stopPropagation(); player.jump(e.id); }}><Cover url={t?.cover_url} name={t?.album ?? " "} size={40} /></button>
      {#if t === undefined}<b>…</b>{:else}<SongNames {t} album={false} />{/if}
      <small class="figures">{clock(t?.duration_ms)}</small>
    </span>
  </li>
{/snippet}

{#snippet row(e: Schemas["Entry"])}
  {@const t = known.get(e.track)}
  {@const own = player.queued.some((q) => q.id === e.id)}
  <li
    draggable="true"
    class:over={over === e.id}
    ondragstart={(ev) => { dragged = e.id; if (t !== undefined) drag.start(ev, [t]); }}
    ondragend={() => { dragged = over = undefined; drag.end(); }}
    ondragover={(ev) => { if (own && dragged !== undefined && dragged !== e.id) { ev.preventDefault(); over = e.id; } }}
    ondragleave={() => { over = undefined; }}
    ondrop={(ev) => { if (dragged === undefined) return; ev.preventDefault(); ev.stopPropagation(); player.move(dragged, e.id); dragged = over = undefined; drag.end(); }}
    oncontextmenu={(ev) => { if (t !== undefined) more(ev, e, t); }}
  >
    <!-- The cover (and on a phone the row) plays it; the names go to their pages (links.ts). -->
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <span class="song" onclick={(ev) => { if (t !== undefined && !onLink(ev)) player.jump(e.id); }}>
      <button type="button" class="pic" aria-label="Play {t?.title ?? ''}" disabled={t === undefined} onclick={(ev) => { ev.stopPropagation(); player.jump(e.id); }}><Cover url={t?.cover_url} name={t?.album ?? " "} size={40} /></button>
      {#if t === undefined}<b>…</b>{:else}<SongNames {t} album={false} />{/if}
      <small class="figures">{clock(t?.duration_ms)}</small>
    </span>
    {#if t !== undefined}
      <button
        type="button"
        class="round"
        aria-label="More about {t.title}"
        onclick={(ev) => { more(ev, e, t); }}
      >
        <Icon name="more" />
      </button>
    {/if}
  </li>
{/snippet}

<!-- Songs dragged from any list join the queue here. -->
<div class="drop" {@attach songDrop((tracks) => { if (dragged === undefined) player.enqueue(tracks.map((x) => x.id)); })}>
{#if player.played.length > 0}
  <button type="button" class="back" aria-expanded={back} onclick={() => (back = !back)}><Icon name="history" size={16} />{back ? "Hide what played before" : `Played before (${String(player.played.length)})`}</button>
  {#if back}<ol>{#each before as e, i (`${String(i)}:${String(e.id)}`)}{@render earlier(e)}{/each}</ol>{/if}
{/if}
{#if left === 0}
  <p><small>Nothing after this song. Drag songs here to queue them.</small></p>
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
</div>

<style>
  .drop {
    min-height: 100%;
    border-radius: var(--radius-control);
  }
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
  .back {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 36px;
    margin-bottom: 6px;
    color: var(--ink-soft);
    font-size: var(--size-small);
    font-weight: 600;
  }
  .back:hover {
    color: var(--ink);
  }
  .earlier {
    opacity: 0.72;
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
    min-width: 0;
    padding: 5px 0 5px 8px;
    cursor: default;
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
