<script lang="ts">
  // A song that isn't here yet, in the row of any other song. The first time somebody wants it, it
  // gets its place on the server; no file is kept.
  import type { Track } from "../data";
  import { clock } from "../format";
  import { marks } from "../marks.svelte";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { songMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Heart from "./Heart.svelte";
  import Icon from "./Icon.svelte";

  interface Props {
    title: string;
    artists: readonly string[];
    album?: string | null | undefined;
    /** Where it comes from, or what is known about it. */
    from: string;
    cover: string | null | undefined;
    length: number | null | undefined;
    /** Its place in the library; nothing when a person still has to choose. */
    fetch: () => Promise<Track | undefined>;
    /** The place it got already. */
    placed?: Track | undefined;
  }
  const { title, artists, album = "", from, cover, length, fetch, placed }: Props = $props();
  let got: Track | undefined = $state.raw();
  let busy = $state(false);
  const t = $derived(placed ?? got);

  async function use(then: (t: Track) => void): Promise<void> {
    if (t === undefined) {
      busy = true;
      try {
        got = await fetch();
      } finally {
        busy = false;
      }
    }
    if (t !== undefined) then(t);
  }
  const play = (): void => {
    notices.attempt(use((x) => { player.play({ kind: "tracks" }, [x.id]); }));
  };
  const more = (e: MouseEvent): void => {
    e.preventDefault();
    notices.attempt(use((x) => { songMenu(e, [x]); }));
  };
</script>

<li class="song" class:now={t !== undefined && player.track?.id === t.id} class:busy oncontextmenu={more}>
  <button type="button" class="pic" aria-label="Play {title}" disabled={busy} onclick={play}>
    <Cover url={t?.cover_url ?? cover} name={album === null || album === "" ? title : album} size={40} /><span class="p"><Icon name="play" fill size={15} /></span>
  </button>
  <span>
    <button type="button" class="title cut" disabled={busy} onclick={play}>{title}</button>
    <small class="cut">{artists.join(", ")}</small>
  </span>
  <span class="soft cut album">{album ?? ""}</span>
  <span class="soft cut from">{busy ? "Getting it ready…" : from}</span>
  {#if t === undefined}
    <button type="button" class="round heart" aria-label="Love {title}" disabled={busy} onclick={() => { notices.attempt(use((x) => { marks.love({ kind: "recording", id: x.recording }, true); })); }}><Icon name="heart" size={18} /></button>
  {:else}
    <Heart of={{ kind: "recording", id: t.recording }} {title} />
  {/if}
  <span class="soft figures time">{clock(length)}</span>
  <button type="button" class="round" aria-label="More about {title}" onclick={more}><Icon name="more" /></button>
</li>

<style>
  li {
    display: grid;
    grid-template-columns: 40px minmax(0, 2.4fr) minmax(0, 1.6fr) 122px 40px 52px 40px;
    gap: 14px;
    align-items: center;
    height: 52px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  .busy {
    opacity: 0.7;
  }
  .pic {
    position: relative;
  }
  .p {
    position: absolute;
    inset: 0;
    display: none;
    place-items: center;
    border-radius: var(--radius-cover);
    background: color-mix(in oklab, var(--panel) 70%, transparent);
  }
  li:hover .p,
  .pic:focus-visible .p {
    display: grid;
  }
  .soft {
    color: var(--ink-soft);
  }
  .time {
    text-align: end;
  }
  @media (max-width: 900px) {
    li {
      grid-template-columns: 40px minmax(0, 1fr) 110px 40px 52px 40px;
    }
    .album {
      display: none;
    }
  }
  @media (max-width: 720px) {
    li {
      grid-template-columns: 40px minmax(0, 1fr) 40px 40px;
      gap: 10px;
    }
    .from,
    .time {
      display: none;
    }
  }
</style>
