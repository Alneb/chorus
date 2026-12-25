<script lang="ts">
  // One's music as a map (docs/design/TASTE-MAP.md): artists as places, areas, time, what lies next to them, and plays from any place.
  import type { Attachment } from "svelte/attachments";
  import { api, type Schemas } from "../lib/api/client";
  import { must } from "../lib/data";
  import { artistCard } from "../lib/found";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { areaName, areaNames, hueOf, named, playsOf, sizes, under, whole, yearsOf, zoomed, type View } from "../lib/tasteMap";
  import { playRadioAmong, playRadioAround } from "../lib/ui/actions";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";

  type TasteMap = Schemas["TasteMapDto"];
  type Artist = Schemas["DiscoverArtist"];
  interface Spot { x: number; y: number; r: number; name: string; artist: Artist; area: number | undefined; note: string }

  let map: TasteMap = $state.raw({ made_at: null, places: [], areas: [], fresh: [] });
  const load = async (): Promise<void> => { map = must(await api.GET("/api/discover/map")); };

  const years = $derived(yearsOf(map.places));
  /** Its place in `years`; the last one, after them all, is every year together. */
  let at: number | undefined = $state();
  const year = $derived(at === undefined ? undefined : years[at]);
  const size = $derived(sizes(map.places, year));

  const names = $derived(new Map(map.places.map((p) => [p.artist.mbid, p.artist.name])));
  const spots: Spot[] = $derived([
    ...map.places.map((p, i) => ({ x: p.x, y: p.y, r: size[i] ?? p.radius, name: p.artist.name, artist: p.artist, area: p.area, note: `${count(playsOf(p, year), "play")}${year === undefined ? "" : ` in ${String(year)}`}` })),
    ...(map.fresh ?? []).map((f) => ({
      x: f.x, y: f.y, r: f.radius, name: f.artist.name, artist: f.artist, area: undefined,
      note: `New to you, near ${new Intl.ListFormat("en-GB").format(f.because.flatMap((m) => names.get(m) ?? []))}`,
    })),
  ]);

  let wide = $state(1000);
  let high = $state(600);
  const all = $derived(whole(map.places.map((p) => ({ x: p.x, y: p.y, r: p.radius })), wide / Math.max(1, high)));
  let moved: View | undefined = $state.raw();
  // A window of another shape shows the same middle.
  const view: View = $derived(moved === undefined ? all : { ...moved, h: (moved.w * high) / wide, y: moved.y + (moved.h - (moved.w * high) / wide) / 2 });
  /** How much of the map a pixel is. */
  const dot = $derived(view.w / Math.max(1, wide));
  const titles = $derived(areaNames(map.places, map.areas));
  /** The areas' names first, then the artists'. */
  const said = $derived(named([...titles, ...spots], view, dot));

  let chosen: string | undefined = $state();
  const it = $derived(spots.find((s) => s.artist.mbid === chosen));
  const playing = $derived(player.track?.artist_id ?? undefined);
  const middle = (v: View): { x: number; y: number } => ({ x: v.x + v.w / 2, y: v.y + v.h / 2 });
  const nearer = (by: number): void => { moved = zoomed(view, by, middle(view), all.w); };

  /** Dragging moves the map, the wheel and two fingers bring it nearer, a touch chooses a place. */
  const handled: Attachment<SVGSVGElement> = (svg) => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- the fingers on the map: nothing shows them
    const down = new Map<number, { x: number; y: number }>();
    let still = false;
    const on = (e: { clientX: number; clientY: number }): { x: number; y: number } => {
      const box = svg.getBoundingClientRect();
      return { x: view.x + (e.clientX - box.left) * dot, y: view.y + (e.clientY - box.top) * dot };
    };
    const apart = (): number => {
      const [a, b] = [...down.values()];
      return a === undefined || b === undefined ? 0 : Math.hypot(a.x - b.x, a.y - b.y);
    };
    const press = (e: PointerEvent): void => {
      if (e.button !== 0) return;
      still = down.size === 0;
      down.set(e.pointerId, { x: e.clientX, y: e.clientY });
      svg.setPointerCapture(e.pointerId);
    };
    const move = (e: PointerEvent): void => {
      const was = down.get(e.pointerId);
      if (was === undefined) return;
      const [dx, dy] = [e.clientX - was.x, e.clientY - was.y];
      // A finger trembles.
      if (still && Math.hypot(dx, dy) < 6) return;
      still = false;
      const before = apart();
      down.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (down.size === 1) moved = { ...view, x: view.x - dx * dot, y: view.y - dy * dot };
      else if (before > 0) {
        const [a, b] = [...down.values()];
        if (a !== undefined && b !== undefined) moved = zoomed(view, apart() / before, on({ clientX: (a.x + b.x) / 2, clientY: (a.y + b.y) / 2 }), all.w);
      }
    };
    const lift = (e: PointerEvent): void => {
      if (!down.delete(e.pointerId) || !still || e.type !== "pointerup") return;
      const found = under(spots, on(e), 14 * dot);
      chosen = found === undefined ? undefined : spots[found]?.artist.mbid;
    };
    const wheel = (e: WheelEvent): void => {
      e.preventDefault();
      moved = zoomed(view, Math.exp(-e.deltaY * (e.deltaMode === 1 ? 0.05 : 0.0016)), on(e), all.w);
    };
    svg.addEventListener("pointerdown", press);
    svg.addEventListener("pointermove", move);
    svg.addEventListener("pointerup", lift);
    svg.addEventListener("pointercancel", lift);
    svg.addEventListener("wheel", wheel, { passive: false });
    return () => {
      svg.removeEventListener("pointerdown", press);
      svg.removeEventListener("pointermove", move);
      svg.removeEventListener("pointerup", lift);
      svg.removeEventListener("pointercancel", lift);
      svg.removeEventListener("wheel", wheel);
    };
  };

  const radio = (a: Artist): void => { if (a.id !== null && a.id !== undefined) notices.attempt(playRadioAround(a.id), "Looking for songs near it…"); };
  const ours = (all: readonly Spot[]): Schemas["ArtistUid"][] => all.flatMap((s) => s.artist.id ?? []);
  const among = (all: readonly Spot[]): void => { notices.attempt(playRadioAmong(ours(all)), "Looking for songs near them…"); };
  const byArea = $derived(map.areas.map((a, i) => ({ area: a, i, its: spots.filter((s) => s.area === i) })));
</script>

{#snippet artists(all: Spot[])}
  <ul>
    {#each all as s (s.artist.mbid)}
      <li><a href={href(artistCard(s.artist).to)}>{s.name}</a> <small>{s.note}</small></li>
    {/each}
  </ul>
{/snippet}

<HistoryHead page="map" />
<Load {load}>
  {#if map.made_at === null || map.made_at === undefined || map.places.length === 0}
    <p class="none">There is no map yet. It is made once a day from the artists you play.</p>
  {:else}
    <div class="map" bind:clientWidth={wide} bind:clientHeight={high}>
      <svg viewBox="{view.x} {view.y} {view.w} {view.h}" role="img" aria-label="A map of the artists you play; the same is listed below" {@attach handled}>
        {#each spots as s (s.artist.mbid)}
          <circle cx={s.x} cy={s.y} r={s.r} class:fresh={s.area === undefined} class:chosen={s.artist.mbid === chosen} class:playing={playing !== undefined && s.artist.id === playing} style:--hue={s.area === undefined ? undefined : hueOf(s.area)} stroke-width={2 * dot} />
        {/each}
        {#each spots as s, i (s.artist.mbid)}
          {@const at = said.get(titles.length + i)}
          {#if at !== undefined}<text x={at.x} y={at.y + 10 * dot} font-size={12 * dot} stroke-width={3 * dot}>{s.name}</text>{/if}
        {/each}
        {#each titles as t, i (t.area)}
          {@const at = said.get(i)}
          {#if at !== undefined}<text class="area" x={at.x} y={at.y + (t.size - 2) * dot} font-size={t.size * dot} stroke-width={4 * dot} style:--hue={hueOf(t.area)}>{t.name}</text>{/if}
        {/each}
      </svg>
      <div class="zoom">
        <button type="button" class="round" aria-label="Nearer" title="Nearer" onclick={() => { nearer(1.5); }}>+</button>
        <button type="button" class="round" aria-label="Farther" title="Farther" onclick={() => { nearer(1 / 1.5); }}>−</button>
        <button type="button" class="quiet small" onclick={() => { moved = undefined; }}>Whole map</button>
      </div>
      {#if it !== undefined}
        <div class="card" role="status">
          <strong>{it.name}</strong>
          <span>{it.note}</span>
          <div class="acts">
            {#if it.artist.id !== null && it.artist.id !== undefined}<button type="button" class="go" onclick={() => { radio(it.artist); }}><Icon name="mix" />Start radio</button>{/if}
            <a class="quiet" href={href(artistCard(it.artist).to)}><Icon name="artists" />Go to the artist</a>
          </div>
        </div>
      {/if}
    </div>
    {#if years.length > 1}
      <label class="years">
        <span>{year ?? "All years"}</span>
        <input type="range" min="0" max={years.length} step="1" value={at ?? years.length} aria-valuetext={String(year ?? "All years")} oninput={(e) => { const n = Number(e.currentTarget.value); at = n === years.length ? undefined : n; }} />
      </label>
    {/if}
    {#each byArea as { area, i, its } (i)}
      <details>
        <summary><i style:--hue={hueOf(i)}></i>{areaName(area)} <small>{count(its.length, "artist")}</small></summary>
        {#if ours(its).length > 0}<button type="button" class="quiet small" onclick={() => { among(its); }}><Icon name="mix" />Start radio</button>{/if}
        {@render artists(its)}
      </details>
    {/each}
    {#if (map.fresh ?? []).length > 0}
      <details>
        <summary><i class="new"></i>New to you <small>{count((map.fresh ?? []).length, "artist")}</small></summary>
        {@render artists(spots.filter((s) => s.area === undefined))}
      </details>
    {/if}
  {/if}
</Load>

<style>
  .none {
    padding: 14px 28px;
    color: var(--ink-soft);
  }
  .map {
    position: relative;
    /* The years are in view below it. */
    height: clamp(320px, 100dvh - 355px, 760px);
    margin: 0 28px;
    overflow: hidden;
    border-radius: var(--radius-panel);
    background: var(--card);
  }
  svg {
    display: block;
    width: 100%;
    height: 100%;
    cursor: grab;
    touch-action: none;
    user-select: none;
  }
  svg:active {
    cursor: grabbing;
  }
  circle,
  summary i {
    --of: light-dark(oklch(0.62 0.13 var(--hue)), oklch(0.72 0.12 var(--hue)));
  }
  circle {
    fill: var(--of);
    stroke: none;
    transition: r 0.35s ease;
  }
  .fresh {
    fill: var(--panel);
    stroke: var(--ink-soft);
  }
  .playing {
    stroke: var(--accent);
  }
  .chosen {
    stroke: var(--ink);
  }
  text {
    fill: var(--ink);
    stroke: var(--panel);
    paint-order: stroke;
    text-anchor: middle;
    pointer-events: none;
  }
  .area {
    fill: light-dark(oklch(0.45 0.13 var(--hue)), oklch(0.85 0.1 var(--hue)));
    font-weight: 700;
  }
  .zoom {
    position: absolute;
    top: 10px;
    inset-inline-end: 10px;
    display: flex;
    gap: 6px;
  }
  .zoom .round {
    background: var(--panel);
    font-size: 18px;
  }
  .card {
    position: absolute;
    bottom: 12px;
    inset-inline-start: 12px;
    display: grid;
    gap: 6px;
    max-width: min(360px, calc(100% - 24px));
    padding: 14px 16px;
    border-radius: var(--radius-panel);
    background: var(--panel);
    box-shadow: 0 4px 18px rgb(0 0 0 / 18%);
  }
  .card span,
  small {
    color: var(--ink-soft);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 4px;
  }
  .years {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px 28px;
  }
  .years span {
    min-width: 5.5em;
    font-weight: 600;
  }
  .years input {
    flex: 1;
  }
  details {
    padding: 0 28px;
  }
  summary {
    padding: 10px 0;
    font-weight: 600;
    cursor: pointer;
  }
  summary i {
    display: inline-block;
    width: 12px;
    height: 12px;
    margin-inline-end: 10px;
    border-radius: 50%;
    background: var(--of);
  }
  summary .new {
    border: 2px solid var(--ink-soft);
    background: none;
  }
  ul {
    columns: 260px;
    margin: 0 0 10px;
    padding: 0 0 0 22px;
    list-style: none;
  }
  li {
    padding: 4px 0;
    break-inside: avoid;
  }
  @media (max-width: 720px) {
    .map {
      height: 62vh;
      margin: 0 10px;
    }
    .years,
    details {
      padding-inline: 18px;
    }
    summary {
      min-height: 44px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    circle {
      transition: none;
    }
  }
</style>
