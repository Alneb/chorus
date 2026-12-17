<script lang="ts">
  // The music on this device, and nothing else: what plays without the server (the app only).
  // Without a connection it takes the home page's place. Everything here comes from the device.
  import { learn, messageOf, type Track } from "../lib/data";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { offline, offlineSongs, type Kept } from "../lib/offline.svelte";
  import { player } from "../lib/player";
  import { plain } from "../lib/search";
  import Cover from "../lib/ui/Cover.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import KeepHere from "../lib/ui/KeepHere.svelte";
  import { openKept } from "../lib/ui/kept";
  import PlaylistPicture from "../lib/ui/PlaylistPicture.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { sorts } from "../lib/ui/sorting.svelte";
  import { trackKeys } from "../lib/view";

  let known: ReadonlyMap<string, Track> = $state.raw(new Map());
  let problem = $state("");
  let words = $state("");
  /** Not reactive: only the effect below reads it. */
  const asked: Partial<Record<string, boolean>> = {};
  const view = $derived(offline.view);

  // Downloads end one by one: only the songs not asked for yet are.
  $effect(() => {
    const fresh = (view?.here ?? []).filter((id) => asked[id] !== true);
    if (fresh.length === 0) return;
    for (const id of fresh) asked[id] = true;
    offlineSongs(fresh).then(
      (songs) => {
        learn(songs);
        known = new Map([...known, ...songs.map((t) => [t.id, t] as const)]);
        problem = "";
      },
      (e: unknown) => {
        for (const id of fresh) asked[id] = false;
        problem = messageOf(e);
      },
    );
  });

  const here = $derived((view?.here ?? []).flatMap((id) => known.get(id) ?? []));
  const found = $derived.by(() => {
    const parts = plain(words).split(" ");
    const all = here.filter((t) => {
      const name = plain(`${t.title} ${t.artist} ${t.album}`);
      return parts.every((w) => name.includes(w));
    });
    return sorts.arrange("device", all, trackKeys);
  });
  const ids = $derived(found.map((t) => t.id));
  const coverOf = (k: Kept): string | null | undefined =>
    here.find((t) => (k.pin.kind === "artist" ? t.artist : k.pin.kind === "track" ? t.title : t.album) === k.title)?.cover_url;
</script>

<header>
  <h1>On this device</h1>
  {#if view !== undefined}<p class="soft">{view.line}</p>{/if}
</header>

{#if !offline.available}
  <p class="soft empty">Music is kept on a device by the chorus app, not by the browser.</p>
{:else if view === undefined}
  <p class="soft empty" role="status">Looking at what is here…</p>
{:else}
  {#if view.problem !== null || problem !== ""}<p class="empty" role="alert">{view.problem ?? problem}</p>{/if}
  {#if view.kept.length > 0}
    <section>
      <h2>Kept here</h2>
      <ul class="grid kept">
        {#each view.kept as k (`${k.pin.kind}:${k.pin.id}`)}
          <li>
            <button type="button" onclick={() => { notices.attempt(openKept(k.pin)); }}>
              {#if k.pin.kind === "playlist"}<PlaylistPicture id={k.pin.id} name={k.title} size={180} />
              {:else}<Cover url={coverOf(k)} name={k.title} size={180} round={k.pin.kind === "artist"} />{/if}
              <b class="cut">{k.title}</b>
            </button>
            <span class="facts">
              <small class="cut">{k.here === k.songs ? count(k.songs, "song") : `${String(k.here)} of ${count(k.songs, "song")}`} · {k.size}</small>
              <KeepHere kind={k.pin.kind} id={k.pin.id} title={k.title} />
            </span>
            {#if k.here < k.songs}<progress max={k.songs} value={k.here} aria-label="{k.title}: songs downloaded"></progress>{/if}
          </li>
        {/each}
      </ul>
    </section>
  {/if}
  {#if view.here.length === 0}
    <p class="soft empty">Nothing is here yet. Open an album, an artist or a playlist and press <Icon name="keep" size={16} /> to download it. What you play is kept too, for a while.</p>
  {:else}
    <h2 class="songs">Songs <SortBy view="device" /></h2>
    <div class="acts">
      <button type="button" class="go" disabled={ids.length === 0} onclick={() => { player.play({ kind: "tracks" }, ids, player.shuffled ? undefined : 0); }}><Icon name="play" fill />Play</button>
      <button type="button" class="quiet" disabled={ids.length === 0} onclick={() => { player.shuffle({ kind: "tracks" }, ids); }}><Icon name="shuffle" />Shuffle</button>
      <input class="field" type="search" placeholder="Find a song here" aria-label="Find a song on this device" bind:value={words} />
    </div>
    {#if found.length === 0 && words !== ""}<p class="soft empty">No song on this device has those words.</p>{/if}
    <SongTable tracks={found} play={(i) => { player.play({ kind: "tracks" }, ids, i); }} />
  {/if}
{/if}

<style>
  header {
    padding: 26px 28px 12px;
  }
  header p {
    margin-top: 10px;
  }
  .soft {
    color: var(--ink-soft);
  }
  .empty,
  h2 {
    padding: 8px 28px;
  }
  .empty :global(svg) {
    display: inline;
    vertical-align: -3px;
  }
  .songs {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .kept button:first-child {
    display: block;
    width: 100%;
    text-align: start;
  }
  .kept b {
    margin-top: 9px;
  }
  .facts {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
  }
  progress {
    appearance: none;
    display: block;
    width: 100%;
    height: 4px;
    border: 0;
    border-radius: 2px;
    background: var(--hover);
  }
  progress::-webkit-progress-bar {
    border-radius: 2px;
    background: var(--hover);
  }
  progress::-webkit-progress-value {
    border-radius: 2px;
    background: var(--accent);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    padding: 0 28px 12px;
  }
  .acts .field {
    flex: 1 1 180px;
    max-width: 320px;
  }
  @media (max-width: 720px) {
    header,
    h2,
    .empty,
    .acts {
      padding-inline: 18px;
    }
  }
</style>
