<script lang="ts">
  // Songs, with how often one played them where that is told.
  import type { Schemas } from "../api/client";
  import { learn } from "../data";
  import { count } from "../format";
  import { playLoose } from "../loose";
  import { player, type Source } from "../player";
  import { openMenu } from "./actions";
  import Cover from "./Cover.svelte";
  /** `title`: left out where the place says it. `under`: what stands under a title. On an artist's page it is the album. `all`: the rest can be shown too.
   *  `alone`: a song that is picked goes on as a radio around it, else the rest of the list follows. */
  interface Props { title?: string; songs: readonly { track: Schemas["TrackDto"]; plays?: number }[]; under?: "artist" | "album"; source?: Source; all?: boolean; alone?: boolean }
  const { title = "", songs, under = "artist", source = { kind: "tracks" }, all = false, alone = false }: Props = $props();
  const FIRST = 5;
  let more = $state(false);

  function play(from = 0): void {
    const tracks = songs.map((s) => s.track);
    learn(tracks);
    player.play(source, tracks.map((x) => x.id), from);
  }
  function pick(i: number): void {
    if (!alone) { play(i); return; }
    learn(songs.map((s) => s.track));
    playLoose(songs.map((s) => s.track.id), i, source);
  }
</script>

<section>
  <h2 class:bare={title === ""}>{title} <button type="button" class="these" onclick={() => { play(); }}>Play these</button></h2>
  <ol>
    {#each songs.slice(0, more ? songs.length : FIRST) as { track: t, plays }, i (t.id)}
      <li><button type="button" class="song-row" class:now={player.track?.id === t.id} onclick={() => { pick(i); }} oncontextmenu={(e) => { openMenu(e, { kind: "songs", tracks: [t], place: { in: "list" } }); }}>
        <span class="pic"><Cover url={t.cover_url} name={t.album} size={42} /></span>
        <span><b class="cut title">{t.title}</b><small class="cut">{t[under]}</small></span>
        {#if plays !== undefined}<small class="figures">{count(plays, "play")}</small>{/if}
      </button></li>
    {/each}
  </ol>
  {#if all && songs.length > FIRST}<button type="button" class="these" aria-expanded={more} onclick={() => { more = !more; }}>{more ? "Show less" : "See more"}</button>{/if}
</section>

<style>
  h2 {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  .bare {
    justify-content: flex-end;
    margin-bottom: 0;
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
