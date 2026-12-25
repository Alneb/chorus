<script lang="ts">
  // Songs with how often one played them.
  import type { Schemas } from "../api/client";
  import { learn } from "../data";
  import { count } from "../format";
  import { playLoose } from "../loose";
  import { player } from "../player";
  import { openMenu } from "./actions";
  import Cover from "./Cover.svelte";
  /** `under`: what stands under a title. On an artist's page it is the album.
   *  `alone`: a song that is picked goes on as a radio around it, else the rest of the list follows. */
  const { title, songs, under = "artist", alone = false }: { title: string; songs: readonly Schemas["HeardSong"][]; under?: "artist" | "album"; alone?: boolean } = $props();
  const FIRST = 5;

  function play(from = 0): void {
    const tracks = songs.map((s) => s.track);
    learn(tracks);
    player.play({ kind: "tracks" }, tracks.map((x) => x.id), from);
  }
  function pick(i: number): void {
    if (!alone) { play(i); return; }
    learn(songs.map((s) => s.track));
    playLoose(songs.map((s) => s.track.id), i);
  }
</script>

<section>
  <h2>{title} <button type="button" class="these" onclick={() => { play(); }}>Play these</button></h2>
  <ol>
    {#each songs.slice(0, FIRST) as { track: t, plays }, i (t.id)}
      <li><button type="button" class="song-row" class:now={player.track?.id === t.id} onclick={() => { pick(i); }} oncontextmenu={(e) => { openMenu(e, { kind: "songs", tracks: [t], place: { in: "list" } }); }}>
        <span class="pic"><Cover url={t.cover_url} name={t.album} size={42} /></span>
        <span><b class="cut title">{t.title}</b><small class="cut">{t[under]}</small></span>
        <small class="figures">{count(plays, "play")}</small>
      </button></li>
    {/each}
  </ol>
</section>

<style>
  h2 {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  ol {
    margin-inline: -8px;
  }
  li button {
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
</style>
