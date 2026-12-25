<script lang="ts">
  import { MediaQuery } from "svelte/reactivity";
  import { api } from "../lib/api/client";
  import { albumShelf, everything, heardAlbums, monthsSongs, must, type Album } from "../lib/data";
  import { ago, count } from "../lib/format";
  import { missed } from "../lib/listening";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { begun } from "../lib/player/latest";
  import { href } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import DriveDisc from "../lib/ui/DriveDisc.svelte";
  import Greeting from "../lib/ui/Greeting.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import MostPlayed from "../lib/ui/MostPlayed.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import YourWeek from "../lib/ui/YourWeek.svelte";
  import { openMenu, playRadioAround } from "../lib/ui/actions";
  import { menu } from "../lib/ui/menu.svelte";
  import { yourItems } from "../lib/ui/you";
  import type { Me } from "../lib/session";

  const { me }: { me: Me } = $props();

  const small = new MediaQuery("max-width: 720px");

  async function shuffle(): Promise<void> {
    const still = begun();
    const { from, tracks } = await everything();
    if (tracks.length === 0) notices.say("Your library is empty. Something new plays without it.");
    else if (still()) player.play(from, tracks);
  }

  /** Asked for in place of the first ones picked. */
  let others: Album[] | undefined = $state.raw();
  async function pickOthers(): Promise<void> {
    others = must(await api.GET("/api/library/albums", { params: { query: { order: "random", limit: 24 } } })).items;
  }
</script>

<Greeting>
  {#if small.current}
    <button type="button" class="round" aria-label="Play something new" onclick={() => { notices.attempt(playRadioAround()); }}><Icon name="mix" size={22} /></button>
    <!-- Phones have no side bar: settings, this device and signing out are reached from here. -->
    <button type="button" class="round" aria-label="Shuffle everything" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" size={22} /></button>
    <button type="button" class="round" aria-haspopup="menu" aria-label="You: settings, this device" onclick={(e) => { menu.open(e, yourItems(me, true)); }}><Icon name="settings" size={22} /></button>
  {:else}
    <button type="button" class="go" title="A radio of music you don’t know, near what you like" onclick={() => { notices.attempt(playRadioAround()); }}><Icon name="mix" />Something new</button>
    <button type="button" class="go" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" />Shuffle everything</button>
  {/if}
</Greeting>

<DriveDisc />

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
        <MostPlayed title="Most played this month" {songs} alone />
      {/if}
    {/snippet}
  </Load>
  <YourWeek />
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
        {#if me.manage === true}
          <h2>There is no music here yet</h2>
          <p>Tell the server which folder your music is in. Until then, Search finds songs on the streaming services.</p>
          <p class="ways"><a class="go" href={href({ page: "server", tab: "library" })}><Icon name="folder" />Add a music folder</a><a class="quiet" href="/search"><Icon name="search" />Search</a></p>
        {:else}
          <h2>Your library is empty</h2>
          <ul class="how">
            <li><b>Find</b> any song, album or artist by its name in Search. It plays from YouTube Music and other streaming services.</li>
            <li><b>Love</b> a song with its heart, and it is under Loved songs. The heart of an album saves it under Albums.</li>
            <li><b>Collect</b> songs in playlists: “Add to a playlist” is in the menu of every song and album.</li>
          </ul>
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
  .how {
    display: grid;
    gap: 12px;
    max-width: 640px;
    margin: 0 0 16px;
    padding: 0;
    color: var(--ink-soft);
    list-style: none;
  }
  .how b {
    color: var(--ink);
  }
  .ways {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
    gap: 20px 44px;
    padding: 14px 28px;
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
    .pair {
      padding-inline: 18px;
    }
  }
</style>
