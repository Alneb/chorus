<script lang="ts">
  // The music on this device, and nothing else: what plays without the server (the app only).
  // Without a connection it takes the home page's place. Everything here comes from the device.
  import { learn, messageOf, type Track } from "../lib/data";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { offline, offlineSongs, type Kept } from "../lib/offline.svelte";
  import Collection from "../lib/ui/Collection.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import DownloadTabs from "../lib/ui/DownloadTabs.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import KeepHere from "../lib/ui/KeepHere.svelte";
  import { openKept } from "../lib/ui/kept";
  import PlaylistPicture from "../lib/ui/PlaylistPicture.svelte";
  import { pageName } from "../lib/ui/pageName.svelte";

  let known: ReadonlyMap<string, Track> = $state.raw(new Map());
  let problem = $state("");
  /** Not reactive: only the effect below reads it. */
  const asked: Partial<Record<string, boolean>> = {};
  const view = $derived(offline.view);

  // Downloads end one by one: only the songs not asked for yet are.
  $effect(() => {
    const fresh = [...(view?.here ?? []), ...(view?.failed ?? []).map((f) => f.track)].filter((id) => asked[id] !== true);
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
  const coverOf = (k: Kept): string | null | undefined =>
    here.find((t) => (k.pin.kind === "artist" ? t.artist : k.pin.kind === "track" ? t.title : t.album) === k.title)?.cover_url;
</script>

<header>
  <h1 {@attach pageName.is("On this device")}>On this device</h1>
  {#if view !== undefined}<p class="soft">{view.line}</p>{/if}
</header>
<DownloadTabs />

{#if !offline.available}
  <p class="soft empty">Music is kept on a device by the chorus app, not by the browser.</p>
{:else if view === undefined}
  <p class="soft empty" role="status">Looking at what is here…</p>
{:else}
  {#if view.problem !== null || problem !== ""}<p class="empty" role="alert">{view.problem ?? problem}</p>{/if}
  {#if view.left > 0}
    <div class="empty arriving"><progress max={view.wanted} value={view.wanted - view.left} aria-label="{String(view.wanted - view.left)} of {count(view.wanted, "song")} downloaded"></progress></div>
  {/if}
  {#if view.failed.length > 0}
    <section class="failed">
      <h2>Not downloaded <button type="button" class="quiet" onclick={() => { notices.attempt(offline.retry()); }}>Try again</button></h2>
      <ul>
        {#each view.failed as f (f.track)}<li><b class="cut">{known.get(f.track)?.title ?? "A song"}</b><small class="soft">{f.why}</small></li>{/each}
      </ul>
    </section>
  {/if}
  {#if view.kept.length > 0}
    <section>
      <h2>Kept here</h2>
      <ul class="grid kept">
        {#each view.kept as k (`${k.pin.kind}:${k.pin.id}`)}
          <li>
            <button type="button" onclick={() => { notices.attempt(openKept(k.pin)); }}>
              {#if k.pin.kind === "playlist"}<PlaylistPicture of={{ id: k.pin.id }} name={k.title} size={180} />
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
    <h2>Everything here <small>{count(here.length, "song")}</small></h2>
    <Collection tracks={here} order="device" what="this device" />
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
  .arriving {
    max-width: 480px;
  }
  .failed h2 {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .failed ul {
    margin: 0;
    padding: 0 28px 12px;
    list-style: none;
  }
  .failed li {
    display: grid;
    padding: 8px 0;
    border-top: 1px solid var(--line);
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
  @media (max-width: 720px) {
    header,
    h2,
    .empty,
    .failed ul {
      padding-inline: 18px;
    }
  }
</style>
