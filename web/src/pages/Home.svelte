<script lang="ts">
  import { albumShelf, heardAlbums, learn, monthsSongs, randomTracks } from "../lib/data";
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

  const hour = new Date().getHours();
  const part = hour < 5 ? "night" : hour < 12 ? "morning" : hour < 18 ? "afternoon" : "evening";
  const greeting = `${new Date().toLocaleDateString("en", { weekday: "long" })} ${part}`;
  const t = $derived(player.track);

  async function mix(): Promise<void> {
    const tracks = await randomTracks(200);
    learn(tracks);
    player.play({ kind: "mix" }, tracks.map((x) => x.id));
  }

  async function onRepeat(): Promise<void> {
    const tracks = (await monthsSongs()).map((s) => s.track);
    learn(tracks);
    player.play({ kind: "mix" }, tracks.map((x) => x.id));
  }
</script>

<header>
  <!-- Phones have no sidebar: settings, app passwords and signing out are reached from here. -->
  <a class="you" href={href({ page: "settings", tab: "look" })} aria-label="Settings and account"><Icon name="settings" size={24} /></a>
  <p>{greeting}</p>
  {#if t === undefined}
    <h1>What shall we play?</h1>
  {:else}
    <h1>{t.title}</h1>
    <p class="by">{t.artist} · {t.album}</p>
  {/if}
  <div class="acts">
    {#if t !== undefined}
      <button type="button" class="go" onclick={player.toggle}>
        <Icon name={player.playing ? "pause" : "play"} fill />{player.playing ? "Pause" : "Carry on"}
      </button>
      <a class="quiet" href={href({ page: "album", id: t.album_id })}>Open album</a>
    {/if}
    <button type="button" class={t === undefined ? "go" : "quiet"} onclick={() => { notices.attempt(mix()); }}>
      <Icon name="shuffle" />Shuffle everything
    </button>
  </div>
</header>

<div class="pair">
  <Load on={changes.history} load={() => heardAlbums("recent")}>
    {#snippet children(heard)}
      {#if heard.length > 0}
        <section>
          <h2>Back to these</h2>
          <div class="tiles">
            {#each heard as { album: a } (a.id)}
              <a href={href({ page: "album", id: a.id })}>
                <span class="pic"><Cover url={a.cover_url} name={a.name} size={48} /></span>
                <span><b class="cut">{a.name}</b><small class="cut">{a.artist}</small></span>
              </a>
            {/each}
          </div>
        </section>
      {/if}
    {/snippet}
  </Load>
  <Load on={changes.history} load={week}>
    {#snippet children(w)}
      {#if w.total > 0}
        {@const top = Math.max(...w.days.map((d) => d.songs), 1)}
        <section class="week">
          <h2>Your week</h2>
          <p><b>{w.whole ? "" : "More than "}{count(w.total, "song")}</b>{#if w.most !== undefined}, mostly <b>{w.most}</b>{/if}.</p>
          <ol>
            {#each w.days as d, i (i)}
              <li aria-label="{d.name}: {count(d.songs, "song")}" title={count(d.songs, "song")}>
                <i class:today={i === 6} style:height="{(d.songs / top) * 100}%"></i><small>{d.name}</small>
              </li>
            {/each}
          </ol>
        </section>
      {/if}
    {/snippet}
  </Load>
</div>
<Load on={changes.history} load={() => heardAlbums("month")}>
  {#snippet children(heard)}
    <Shelf title="Most played" note="in the last 30 days" albums={heard.map((h) => h.album)} under={(i) => count(heard[i]?.plays ?? 0, "play")}>
      {#snippet act()}
        <button type="button" class="quiet small" onclick={() => { notices.attempt(onRepeat()); }}><Icon name="play" fill />Play these songs</button>
      {/snippet}
    </Shelf>
  {/snippet}
</Load>
<Load on={changes.history} load={missed}>
  {#snippet children(heard)}
    <Shelf title="Not heard for a while" note="favourites from over half a year ago" albums={heard.map((h) => h.album)} under={(i) => `last ${ago(heard[i]?.last_at ?? 0)}`} />
  {/snippet}
</Load>

<Load on={changes.library} load={() => albumShelf("newest")}>
  {#snippet children(albums)}<Shelf title="Newly added" {albums} />{/snippet}
</Load>
<Load load={() => albumShelf("random")}>
  {#snippet children(albums)}<Shelf title="Picked at random" note="from your library" {albums} />{/snippet}
</Load>

<style>
  .you {
    display: none;
    position: absolute;
    top: 14px;
    right: 16px;
    padding: 8px;
    color: var(--ink-soft);
  }
  :global(.shell.phone) .you {
    display: block;
  }
  header {
    position: relative;
    display: grid;
    align-content: end;
    gap: 6px;
    min-height: 190px;
    padding: 26px 28px 20px;
    color: var(--ink);
  }
  header p:first-child {
    color: var(--ink-soft);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 12px;
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
    gap: 20px 36px;
    padding: 8px 28px 14px;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: 4px 12px;
    margin: 8px -8px 0;
  }
  .tiles a {
    display: grid;
    grid-template-columns: 48px 1fr;
    gap: 12px;
    align-items: center;
    padding: 6px 8px;
    border-radius: var(--radius-control);
  }
  .tiles a:hover {
    background: var(--hover);
  }
  .pic {
    --cover-radius: 6px;
  }
  .week p {
    margin: 8px 0 12px;
    color: var(--ink-soft);
  }
  .week b {
    color: var(--ink);
  }
  ol {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 8px;
    height: 104px;
  }
  li {
    display: grid;
    grid-template-rows: 1fr auto;
    align-items: end;
    text-align: center;
  }
  li i {
    display: block;
    min-height: 3px;
    border-radius: 4px 4px 2px 2px;
    background: color-mix(in oklab, var(--accent) 42%, var(--panel));
  }
  li .today {
    background: var(--accent);
  }
  li small {
    margin-top: 5px;
  }
  @media (max-width: 720px) {
    header {
      min-height: 160px;
      padding-inline: 18px;
    }
    .pair {
      padding-inline: 18px;
    }
  }
</style>
