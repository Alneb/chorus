<script lang="ts">
  // A song that isn't here yet, in the row of any other song. The first time somebody wants it, it
  // gets its place on the server; no file is kept.
  import type { ComponentProps } from "svelte";
  import type { Track } from "../data";
  import { clock } from "../format";
  import { marks } from "../marks.svelte";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { begun } from "../player/latest";
  import { menuAt } from "./actions";
  import { menu } from "./menu.svelte";
  import Cover from "./Cover.svelte";
  import Heart from "./Heart.svelte";
  import Icon from "./Icon.svelte";
  import { albumTo, onLink, songTo } from "./links";
  import Source from "./Source.svelte";
  import Title from "./Title.svelte";
  import To from "./To.svelte";
  import { router } from "../router.svelte";
  import { standing } from "../standing.svelte";

  interface Props {
    title: string;
    artists: readonly string[];
    album?: string | null | undefined;
    /** The service it streams from (Source.svelte), and words beside it when the mark doesn’t say all. */
    mark: ComponentProps<typeof Source>["streamed"];
    note?: string;
    cover: string | null | undefined;
    length: number | null | undefined;
    /** Its place in the library; nothing when a person still has to choose. */
    fetch: () => Promise<Track | undefined>;
    /** The place it got already. */
    placed?: Track | undefined;
    /** Its number on the album, shown in place of the picture (an album's rows share one). */
    number?: number | null | undefined;
    /** Its place in a list, shown before the picture. */
    rank?: number;
    /** Plays it (the album from here on); without it, the song alone plays. */
    start?: (t: Track) => void;
    /** Why it is proposed, in the place of the album; `all`: the same in full. */
    why?: { says: string; all: string } | undefined;
    /** It is the best guess: a “?” says so, and shows what else it could be. */
    doubt?: (() => void) | undefined;
  }
  const { title, artists, album = "", mark, note, why, cover, length, fetch, placed, number, rank, start = (x): void => { player.play({ kind: "tracks" }, [x.id]); }, doubt }: Props = $props();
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
    const still = begun();
    notices.attempt(use((x) => { if (still()) start(x); }));
  };
  /** Like any song row: a tap plays it, a double click with a mouse. */
  const onControl = (e: Event): boolean => e.target instanceof Element && e.target.closest("button:not(.title)") !== null;
  function tapped(e: MouseEvent): void {
    if (onControl(e) || onLink(e) || !window.matchMedia("(pointer: coarse)").matches) return;
    e.stopPropagation();
    if (!busy) play();
  }
  const more = (e: MouseEvent): void => {
    const at = menu.place(e);
    notices.attempt(use((x) => { menuAt(at, { kind: "songs", tracks: [x], place: { in: "list" }, start: () => { start(x); } }); }));
  };
</script>

<!-- The keyboard has the row's buttons. -->
<li class="song-row" class:now={t !== undefined && player.track?.id === t.id} class:busy class:ranked={rank !== undefined} oncontextmenu={more} onclickcapture={tapped} ondblclick={(e) => { if (!onControl(e) && !busy) play(); }}>
  {#if rank !== undefined}<span class="rank figures soft">{rank}</span>{/if}
  <button type="button" class="pic" aria-label="Play {title}" disabled={busy} onclick={play}>
    {#if number !== undefined}<span class="number figures soft">{number ?? "–"}</span>{:else}<Cover url={t?.cover_url ?? cover} name={album === null || album === "" ? title : album} size={40} />{/if}<span class="p"><Icon name="play" fill size={15} /></span>
  </button>
  <span class:wide={!album && why === undefined}>
    <span class="first">
    <!-- The title goes to the song's page (links.ts), once the song has its place; a first click gives it one. -->
    {#if t !== undefined}<span class="title cut"><To to={songTo(t.recording)} {title}><Title text={title} /></To></span>
    {:else if standing.guest}<span class="title cut" {title}><Title text={title} /></span>
    {:else}<button type="button" class="title cut" {title} disabled={busy} onclick={() => { notices.attempt(use((x) => { const to = songTo(x.recording); if (to !== undefined) router.go(to); })); }}><Title text={title} /></button>{/if}
    <span class="near"><Source streamed={mark} also={t?.also_streams} track={t?.id} /></span>
    </span>
    <small class="cut">{artists.join(", ")}{#if doubt !== undefined} <button type="button" class="doubt" title="This is the best guess. See what else it could be." aria-label="{title} is the best guess: see what else it could be" onclick={doubt}>?</button>{/if}</small>
  </span>
  {#if album}<span class="soft cut album"><To to={t === undefined ? undefined : albumTo(t.album_id)}>{album}</To></span>{:else if why !== undefined}<span class="soft cut album" title={why.all}>{why.says}</span>{/if}
  <span class="soft from">{#if busy}<span class="cut">Getting it ready…</span>{:else}<Source streamed={mark} also={t?.also_streams} track={t?.id} />{#if note !== undefined}<span class="cut">{note}</span>{/if}{/if}</span>
  {#if t === undefined}
    <button type="button" class="round heart" aria-label="Love {title}" disabled={busy} onclick={() => { notices.attempt(use((x) => { marks.love({ kind: "recording", id: x.recording }, true); })); }}><Icon name="heart" size={18} /></button>
  {:else}
    <Heart of={{ kind: "recording", id: t.recording }} {title} />
  {/if}
  <span class="soft figures time">{clock(length ?? t?.duration_ms)}</span>
  <button type="button" class="round" aria-label="More about {title}" onclick={more}><Icon name="more" /></button>
</li>

<style>
  /* The columns of the library's rows (columns.ts), which may stand right above. */
  li {
    display: grid;
    grid-template-columns: 40px minmax(0, 2.4fr) minmax(0, 1.6fr) 128px 40px 52px 40px;
    gap: 14px;
    align-items: center;
    height: 52px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  .ranked {
    grid-template-columns: 36px 40px minmax(0, 2.4fr) minmax(0, 1.6fr) 128px 40px 52px 40px;
  }
  .rank {
    text-align: center;
  }
  .first {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .busy {
    opacity: 0.7;
  }
  .pic {
    position: relative;
  }
  .doubt {
    width: 18px;
    height: 18px;
    margin-inline-start: 4px;
    border-radius: 50%;
    background: var(--hover);
    font-weight: 700;
  }
  .number {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
  }
  .wide {
    grid-column: span 2;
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
  .from {
    display: flex;
    gap: 6px;
    align-items: center;
    min-width: 0;
  }
  .time {
    text-align: end;
  }
  /* Beside the title where the row has no column for it. */
  .near {
    display: none;
  }
  @container songs (max-width: 679.98px) {
    li {
      grid-template-columns: 40px minmax(0, 2.4fr) minmax(0, 1.6fr) 40px 52px 40px;
    }
    .ranked {
      grid-template-columns: 36px 40px minmax(0, 2.4fr) minmax(0, 1.6fr) 40px 52px 40px;
    }
    .from {
      display: none;
    }
    .near {
      display: inline-flex;
    }
  }
  @container songs (max-width: 559.98px) {
    li {
      grid-template-columns: 40px minmax(0, 1fr) 40px 40px;
      gap: 10px;
      height: 56px;
      padding-inline: 8px 0;
    }
    .ranked {
      grid-template-columns: 16px 40px minmax(0, 1fr) 40px 40px;
    }
    .wide {
      grid-column: auto;
    }
    .album,
    .time {
      display: none;
    }
  }
</style>
