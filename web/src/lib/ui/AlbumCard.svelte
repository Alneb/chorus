<script lang="ts">
  import { album as open, learn, type Album } from "../data";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { href } from "../router.svelte";
  import { openMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  import Icon from "./Icon.svelte";
  import { artistTo } from "./links";
  import To from "./To.svelte";

  /** `owned`: says so, where albums that aren't here stand beside it. */
  const { album, note, owned = false }: { owned?: boolean; album: Pick<Album, "id" | "name" | "artist" | "cover_url"> & { artist_id?: Album["artist_id"] }; note?: string | undefined } = $props();
  const more = (e: MouseEvent): void => { openMenu(e, { kind: "album", album: { id: album.id, name: album.name, artist: album.artist, artist_id: album.artist_id ?? null } }); };

  async function play(): Promise<void> {
    const { tracks } = await open(album.id);
    learn(tracks);
    player.play({ kind: "album", id: album.id }, tracks.map((t) => t.id));
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="card"
  oncontextmenu={more}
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
  <span class="name">
    <a href={href({ page: "album", id: album.id })}><b class="cut">{album.name}<Latin text={album.name} /></b></a>
    <button type="button" class="round dots" aria-label="More about {album.name}" onclick={more}><Icon name="more" size={18} /></button>
  </span>
  <small class="cut">{#if note === undefined}<To to={artistTo(album.artist_id)}>{album.artist}</To>{:else}{note}{/if}</small>
</div>

<style>
  /* The whole card opens the album (a tap on a phone, owner's choice); a long press or right
     click gives its menu; Play and "…" sit above the link. */
  .card {
    position: relative;
  }
  .name a::after {
    content: "";
    position: absolute;
    inset: 0;
  }
  .play,
  .dots,
  .owned {
    z-index: 1;
  }
  /* The artist's name goes to the artist, above the card's own link. */
  small :global(a) {
    position: relative;
    z-index: 1;
  }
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
  .name {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .name a {
    flex: 1;
    min-width: 0;
  }
  .dots {
    flex: none;
    width: 28px;
    height: 28px;
    /* The name's line stays as high as on a card without it (FoundOne). */
    margin-block: -4px;
    opacity: 0;
  }
  .card:hover .dots,
  .dots:focus-visible {
    opacity: 1;
  }
  /* A touch screen opens the menu with a long press (the right click of touch). */
  @media (hover: none) {
    .dots {
      display: none;
    }
  }
  @media (hover: none) {
    .play {
      display: none;
    }
  }
</style>
