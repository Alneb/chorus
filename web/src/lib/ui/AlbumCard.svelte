<script lang="ts">
  import { album as open, learn, type Album } from "../data";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { href } from "../router.svelte";
  import { songMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  import Icon from "./Icon.svelte";

  /** `owned`: says so, where albums that aren't here stand beside it. */
  const { album, note, owned = false }: { owned?: boolean; album: Pick<Album, "id" | "name" | "artist" | "cover_url">; note?: string | undefined } = $props();

  async function play(): Promise<void> {
    const { tracks } = await open(album.id);
    learn(tracks);
    player.play({ kind: "album", id: album.id }, tracks.map((t) => t.id));
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="card"
  oncontextmenu={(e) => {
    e.preventDefault();
    notices.attempt(open(album.id).then((p) => { songMenu(e, p.tracks); }));
  }}
>
  <div class="pic">
    <a href={href({ page: "album", id: album.id })} tabindex="-1" aria-hidden="true">
      <Cover url={album.cover_url} name={album.name} size={180} />
    </a>
    {#if owned}<span class="owned" title="In your library" aria-label="In your library" role="img"><Icon name="check" size={13} /></span>{/if}
    <button type="button" class="play" aria-label="Play {album.name}" onclick={() => { notices.attempt(play()); }}>
      <Icon name="play" fill />
    </button>
  </div>
  <a href={href({ page: "album", id: album.id })}><b class="cut">{album.name}<Latin text={album.name} /></b></a>
  <small class="cut">{note ?? album.artist}</small>
</div>

<style>
  .pic {
    position: relative;
    margin-bottom: 9px;
  }
  .owned {
    position: absolute;
    inset: 8px 8px auto auto;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    background: var(--fill);
    color: var(--on-fill);
  }
  .play {
    position: absolute;
    inset: auto 8px 8px auto;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    background: var(--fill);
    color: var(--on-fill);
    opacity: 0;
    transition: opacity 0.12s;
  }
  .card:hover .play,
  .play:focus-visible {
    opacity: 1;
  }
  @media (hover: none) {
    .play {
      display: none;
    }
  }
</style>
