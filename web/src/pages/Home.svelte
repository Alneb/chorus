<script lang="ts">
  import { MediaQuery } from "svelte/reactivity";
  import { api } from "../lib/api/client";
  import { albumShelf, everything, heardAlbums, learn, monthsSongs, must, type Album } from "../lib/data";
  import { ago, count } from "../lib/format";
  import { missed, week } from "../lib/listening";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import { openMenu } from "../lib/ui/actions";
  import { menu } from "../lib/ui/menu.svelte";
  import { yourItems } from "../lib/ui/you";
  import { pageName } from "../lib/ui/pageName.svelte";
  import type { Me } from "../lib/session";

  const { me }: { me: Me } = $props();

  function greets(): string {
    const now = new Date();
    const hour = now.getHours();
    const part = hour < 5 ? "night" : hour < 12 ? "morning" : hour < 18 ? "afternoon" : "evening";
    return `${now.toLocaleDateString("en", { weekday: "long" })} ${part}`;
  }
  // A page left open overnight says good morning too.
  let greeting = $state(greets());
  $effect(() => {
    const timer = setInterval(() => { greeting = greets(); }, 60_000);
    return () => { clearInterval(timer); };
  });
  const small = new MediaQuery("max-width: 720px");
  /** The month's songs shown here; "Play these" takes them all. */
  const FEW = 5;

  async function shuffle(): Promise<void> {
    player.play({ kind: "library" }, await everything());
  }

  /** Asked for in place of the first ones picked. */
  let others: Album[] | undefined = $state.raw();
  async function pickOthers(): Promise<void> {
    others = must(await api.GET("/api/library/albums", { params: { query: { order: "random", limit: 24 } } })).items;
  }

  function onRepeat(songs: Awaited<ReturnType<typeof monthsSongs>>, from = 0): void {
    const tracks = songs.map((s) => s.track);
    learn(tracks);
    player.play({ kind: "tracks" }, tracks.map((x) => x.id), from);
  }
</script>

<header>
  <h1 {@attach pageName.is("Home")}>{greeting}</h1>
  {#if small.current}
    <!-- Phones have no side bar: settings, this device and signing out are reached from here. -->
    <button type="button" class="round" aria-label="Shuffle everything" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" size={22} /></button>
    <button type="button" class="round" aria-haspopup="menu" aria-label="You: settings, this device" onclick={(e) => { menu.open(e, yourItems(me, true)); }}><Icon name="settings" size={22} /></button>
  {:else}
    <button type="button" class="go" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" />Shuffle everything</button>
  {/if}
</header>

<Load extra on={changes.history} load={() => heardAlbums("recent")} last={() => heardAlbums.last("recent")}>
  {#snippet children(heard)}
    {#if !small.current}<Shelf title="Back to these" albums={heard.map((h) => h.album)} />
    {:else if heard.length > 0}
      <div class="tiles">
        {#each heard.slice(0, 6) as { album: a } (a.id)}
          <a href={href({ page: "album", id: a.id })} oncontextmenu={(e) => { openMenu(e, { kind: "album", album: a }); }}><span class="pic"><Cover url={a.cover_url} name={a.name} size={56} /></span><b>{a.name}</b></a>
        {/each}
      </div>
    {/if}
  {/snippet}
</Load>
<div class="pair">
  <Load extra on={changes.history} load={monthsSongs}>
    {#snippet children(songs)}
      {#if songs.length > 0}
        <section>
          <h2>Most played this month <button type="button" class="these" onclick={() => { onRepeat(songs); }}>Play these</button></h2>
          <ol class="songs">
            {#each songs.slice(0, FEW) as { track: t, plays }, i (t.id)}
              <li><button type="button" class="song-row" class:now={player.track?.id === t.id} onclick={() => { onRepeat(songs, i); }} oncontextmenu={(e) => { openMenu(e, { kind: "songs", tracks: [t], place: { in: "list" } }); }}>
                <span class="pic"><Cover url={t.cover_url} name={t.album} size={42} /></span>
                <span><b class="cut title">{t.title}</b><small class="cut">{t.artist}</small></span>
                <small class="figures">{count(plays, "play")}</small>
              </button></li>
            {/each}
          </ol>
        </section>
      {/if}
    {/snippet}
  </Load>
  <Load extra on={changes.history} load={week}>
    {#snippet children(w)}
      {#if w.total > 0}
        {@const top = Math.max(...w.days.map((d) => d.songs), 1)}
        <section class="week">
          <h2>Your week <a class="these" href="/stats">Statistics</a></h2>
          <p>{w.whole ? "" : "More than "}{count(w.total, "song")}{#if w.most !== undefined}, mostly {w.most}{/if}</p>
          <ol class="days">
            {#each w.days as d, i (i)}
              <li aria-label="{d.name}: {count(d.songs, "song")}" title={count(d.songs, "song")}>
                <i class:today={i === 6} style:height="{(d.songs / top) * 100}%"></i><small>{i === 6 ? "Today" : d.name}</small>
              </li>
            {/each}
          </ol>
        </section>
      {/if}
    {/snippet}
  </Load>
</div>
<Load extra on={changes.history} load={() => heardAlbums("month")} last={() => heardAlbums.last("month")}>
  {#snippet children(heard)}<Shelf title="This month’s albums" albums={heard.map((h) => h.album)} under={(i) => count(heard[i]?.plays ?? 0, "play")} />{/snippet}
</Load>
<Load extra on={changes.history} load={missed}>
  {#snippet children(heard)}
    <Shelf title="Not heard for a while" note="favourites from over half a year ago" albums={heard.map((h) => h.album)} under={(i) => `last ${ago(heard[i]?.last_at ?? 0)}`} />
  {/snippet}
</Load>

<Load extra on={changes.library} load={() => albumShelf("newest")} last={() => albumShelf.last("newest")}>
  {#snippet children(albums)}
    <Shelf title="Newly added" {albums} />
    {#if albums.length === 0}
      <section class="start">
        <h2>There is no music here yet</h2>
        {#if me.manage === true}
          <p>Tell the server which folder your music is in. Until then, Search finds songs on the streaming services.</p>
          <p class="ways"><a class="go" href={href({ page: "server", tab: "library" })}><Icon name="folder" />Add a music folder</a><a class="quiet" href="/search"><Icon name="search" />Search</a></p>
        {:else}
          <p>Whoever runs this server can add some. Until then, Search finds songs on the streaming services.</p>
          <p class="ways"><a class="go" href="/search"><Icon name="search" />Search</a></p>
        {/if}
      </section>
    {/if}
  {/snippet}
</Load>
<Load extra load={() => albumShelf("random")}>
  {#snippet children(albums)}
    {@const picked = others ?? albums}
    {#snippet act()}<button type="button" class="these" onclick={() => { notices.attempt(pickOthers()); }}>Others</button>{/snippet}
    <Shelf title="Picked at random" note="from your library" albums={picked} {act} />
  {/snippet}
</Load>

<style>
  header {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 28px 28px 10px;
  }
  h1 {
    flex: 1;
  }
  h2 {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  .start {
    display: grid;
    gap: 14px;
    max-width: 60ch;
    padding: 14px 28px;
    color: var(--ink-soft);
  }
  .start h2 {
    margin: 0;
    color: var(--ink);
  }
  .ways {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
  .these {
    /* A thumb's height, without moving the line. */
    padding: 12px 8px;
    margin: -12px -8px;
    color: var(--accent);
    font-size: 14px;
    font-weight: 600;
  }
  .these:hover {
    text-decoration: underline;
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
    gap: 20px 44px;
    padding: 14px 28px;
  }
  .songs {
    margin-inline: -8px;
  }
  .songs button {
    display: grid;
    grid-template-columns: 42px 1fr auto;
    align-items: center;
    gap: 13px;
    width: 100%;
    min-height: 54px;
    padding: 0 8px;
    border-radius: var(--radius-control);
  }
  .pic {
    --cover-radius: 7px;
  }
  .week p {
    margin-bottom: 16px;
    color: var(--ink-soft);
  }
  .days {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 8px;
    height: 140px;
  }
  .days li {
    display: grid;
    grid-template-rows: 1fr auto;
    align-items: end;
    text-align: center;
  }
  .days i {
    display: block;
    min-height: 3px;
    border-radius: 5px;
    background: color-mix(in oklab, var(--ink) 20%, var(--panel));
  }
  .days .today {
    background: var(--fill);
  }
  .days small {
    margin-top: 5px;
  }
  /* The last albums, a tap away. */
  .tiles {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    padding: 4px 18px 10px;
  }
  .tiles a {
    display: grid;
    grid-template-columns: 56px 1fr;
    align-items: center;
    gap: 10px;
    overflow: hidden;
    padding-inline-end: 8px;
    border-radius: 10px;
    background: var(--hover);
    font-size: 14px;
    line-height: 1.25;
  }
  .tiles .pic {
    --cover-radius: 0;
  }
  .tiles b {
    display: -webkit-box;
    overflow: hidden;
    font-weight: 650;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  @media (max-width: 720px) {
    header {
      padding: 18px 10px 12px 18px;
    }
    h1 {
      font-size: 30px;
    }
    .pair {
      padding-inline: 18px;
    }
    .days {
      height: 96px;
    }
  }
</style>
