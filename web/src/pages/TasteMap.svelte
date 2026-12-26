<script lang="ts">
  // One's music as a map (docs/design/TASTE-MAP.md): artists as places, areas, time, what lies next to them, and plays from any place.
  import type { Attachment } from "svelte/attachments";
  import { api, type Schemas } from "../lib/api/client";
  import { mediaUrl } from "../lib/app";
  import { must, sized } from "../lib/data";
  import { artistCard } from "../lib/found";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { areaName, areaNames, hueOf, land, named, nameOf, playsOf, SHORE, sizes, under, whole, yearsOf, zoomed, type View } from "../lib/tasteMap";
  import { playRadioAmong, playRadioAround } from "../lib/ui/actions";
  import Cover from "../lib/ui/Cover.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";

  type TasteMap = Schemas["TasteMapDto"];
  type Artist = Schemas["DiscoverArtist"];
  interface Spot { x: number; y: number; r: number; name: string; artist: Artist; area: number | undefined; note: string }

  let map: TasteMap = $state.raw({ made_at: null, places: [], areas: [], fresh: [] });
  const load = async (): Promise<void> => { map = must(await api.GET("/api/discover/map")); };

  const years = $derived(yearsOf(map.places));
  /** `undefined`: every year together. */
  let year: number | undefined = $state();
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
  const lands = $derived(map.areas.map((_, i) => land(map.places.filter((p) => p.area === i))));
  const titles = $derived(areaNames(map.places, map.areas, dot));
  /** The areas, the first artist of each, then everybody, the most played first. */
  const said = $derived.by(() => {
    const names = spots.map((s) => nameOf(s, dot));
    const firsts = names.map((n, i) => (spots.findIndex((o) => o.area === spots[i]?.area) === i && spots[i]?.area !== undefined ? n : undefined));
    const at = named([...titles, ...firsts, ...names.map((n, i) => (firsts[i] === undefined ? n : undefined))], spots, view, dot);
    const [first, after] = [titles.length, titles.length + spots.length];
    return { area: (i: number) => at.get(i), artist: (i: number) => at.get(first + i) ?? at.get(after + i) };
  });
  /** Who is drawn large enough for a picture. */
  const FACE = 9;
  let missing: ReadonlySet<string> = $state.raw(new Set());
  const face = (s: Spot): string | undefined => {
    const url = s.artist.picture_url;
    const out = s.x + s.r < view.x || s.x - s.r > view.x + view.w || s.y + s.r < view.y || s.y - s.r > view.y + view.h;
    return url === null || url === undefined || out || s.r < FACE * dot || missing.has(s.artist.mbid) ? undefined : mediaUrl(sized(url, 96));
  };
  const most = $derived(Math.max(1, ...years.map((y) => map.places.reduce((n, p) => n + playsOf(p, y), 0))));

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
  /** Bring an area into view. */
  function go(area: number): void {
    const its = whole(map.places.filter((p) => p.area === area).map((p) => ({ x: p.x, y: p.y, r: p.radius })), wide / Math.max(1, high));
    moved = its;
  }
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
    <div class="sheet">
    <div class="map" bind:clientWidth={wide} bind:clientHeight={high}>
      <svg viewBox="{view.x} {view.y} {view.w} {view.h}" role="img" aria-label="A map of the artists you play; the same is listed beside it" {@attach handled}>
        <defs><clipPath id="face" clipPathUnits="objectBoundingBox"><circle cx=".5" cy=".5" r=".5" /></clipPath></defs>
        {#each lands as d, i (i)}
          <path class="shore" {d} style:--hue={hueOf(i)} stroke-width={2 * SHORE + 2.4 * dot} />
        {/each}
        {#each lands as d, i (i)}
          <path class="land" {d} style:--hue={hueOf(i)} stroke-width={2 * SHORE} />
        {/each}
        {#each spots as s (s.artist.mbid)}
          {@const picture = face(s)}
          <g class:fresh={s.area === undefined} class:chosen={s.artist.mbid === chosen} class:playing={playing !== undefined && s.artist.id === playing} style:--hue={s.area === undefined ? undefined : hueOf(s.area)}>
            <circle cx={s.x} cy={s.y} r={s.r} stroke-width={2 * dot} />
            {#if picture !== undefined}<image href={picture} x={s.x - s.r} y={s.y - s.r} width={2 * s.r} height={2 * s.r} preserveAspectRatio="xMidYMid slice" clip-path="url(#face)" onerror={() => { missing = new Set([...missing, s.artist.mbid]); }} />{/if}
          </g>
        {/each}
        {#each titles as t, i (t.area)}
          {@const at = said.area(i)}
          {#if at !== undefined}<text class="area" x={at.x} y={at.y + t.size * dot} font-size={t.size * dot} stroke-width={4 * dot} style:--hue={hueOf(t.area)}>{t.name}</text>{/if}
        {/each}
        {#each spots as s, i (s.artist.mbid)}
          {@const at = said.artist(i)}
          {#if at !== undefined}<text x={at.x} y={at.y + 11 * dot} font-size={12 * dot} stroke-width={3 * dot}>{s.name}</text>{/if}
        {/each}
      </svg>
      <div class="zoom">
        <button type="button" class="round" aria-label="Nearer" title="Nearer" onclick={() => { nearer(1.5); }}><Icon name="plus" size={18} /></button>
        <button type="button" class="round" aria-label="Farther" title="Farther" onclick={() => { nearer(1 / 1.5); }}><Icon name="minus" size={18} /></button>
        {#if moved !== undefined}<button type="button" class="round" aria-label="Whole map" title="Whole map" onclick={() => { moved = undefined; }}><Icon name="full" size={18} /></button>{/if}
      </div>
      {#if it !== undefined}
        <div class="card" role="status">
          <Cover url={it.artist.picture_url} name={it.name} size={56} round />
          <span class="who"><strong>{it.name}</strong><span>{it.note}</span></span>
          <div class="acts">
            {#if it.artist.id !== null && it.artist.id !== undefined}<button type="button" class="go" onclick={() => { radio(it.artist); }}><Icon name="mix" />Start radio</button>{/if}
            <a class="quiet" href={href(artistCard(it.artist).to)}><Icon name="artists" />Go to the artist</a>
          </div>
        </div>
      {/if}
    </div>
    {#if years.length > 1}
      <div class="years" role="group" aria-label="Year">
        <button type="button" class="all" aria-pressed={year === undefined} onclick={() => { year = undefined; }}>All years</button>
        {#each years as y (y)}
          {@const n = map.places.reduce((sum, p) => sum + playsOf(p, y), 0)}
          <button type="button" aria-pressed={year === y} title={count(n, "play")} onclick={() => { year = year === y ? undefined : y; }}><i style:height="{Math.max(4, (n / most) * 34)}px"></i>{y}</button>
        {/each}
      </div>
    {/if}
    <div class="areas">
      {#each byArea as { area, i, its } (i)}
        <details>
          <summary><i style:--hue={hueOf(i)}></i><span class="cut">{areaName(area)}</span> <small>{its.length}</small></summary>
          <div class="acts">
            <button type="button" class="quiet small" onclick={() => { go(i); }}>Show it</button>
            {#if ours(its).length > 0}<button type="button" class="quiet small" onclick={() => { among(its); }}><Icon name="mix" />Start radio</button>{/if}
          </div>
          {@render artists(its)}
        </details>
      {/each}
      {#if (map.fresh ?? []).length > 0}
        <details>
          <summary><i class="new"></i><span class="cut">New to you</span> <small>{(map.fresh ?? []).length}</small></summary>
          {@render artists(spots.filter((s) => s.area === undefined))}
        </details>
      {/if}
    </div>
    </div>
  {/if}
</Load>

<style>
  .none {
    padding: 14px var(--side);
    color: var(--ink-soft);
  }
  /* The map with its years under it, the areas beside them. */
  .sheet {
    display: grid;
    grid-template: "map areas" minmax(0, 1fr) "years areas" auto / minmax(0, 1fr) 250px;
    gap: 14px 22px;
    height: clamp(420px, 100dvh - 265px, 980px);
    padding: 0 var(--side) 20px;
  }
  .map {
    position: relative;
    grid-area: map;
    min-width: 0;
    overflow: hidden;
    border-radius: var(--radius-panel);
    background: light-dark(oklch(0.93 0.012 235), oklch(0.17 0.012 235));
  }
  svg:not(.map .zoom svg, .map .card svg) {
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
  g,
  summary i {
    --of: light-dark(oklch(0.62 0.13 var(--hue)), oklch(0.74 0.12 var(--hue)));
  }
  path {
    fill: none;
    stroke-linecap: round;
    stroke-linejoin: round;
    pointer-events: none;
  }
  .shore {
    stroke: light-dark(oklch(0.78 0.07 var(--hue)), oklch(0.44 0.07 var(--hue)));
  }
  .land {
    stroke: light-dark(oklch(0.9 0.045 var(--hue)), oklch(0.28 0.045 var(--hue)));
  }
  circle {
    fill: var(--of);
    stroke: light-dark(white, oklch(0.2 0.02 var(--hue)));
    transition: r 0.35s ease;
  }
  .fresh circle {
    fill: var(--panel);
    stroke: var(--ink);
  }
  .playing circle {
    stroke: var(--accent);
  }
  .chosen circle {
    stroke: var(--ink);
  }
  text {
    fill: var(--ink);
    stroke: light-dark(rgb(255 255 255 / 80%), rgb(0 0 0 / 65%));
    paint-order: stroke;
    text-anchor: middle;
    pointer-events: none;
  }
  .area {
    fill: light-dark(oklch(0.42 0.12 var(--hue)), oklch(0.86 0.1 var(--hue)));
    font-weight: 700;
    letter-spacing: 0.02em;
  }
  .zoom {
    position: absolute;
    top: 10px;
    inset-inline-end: 10px;
    display: grid;
    gap: 6px;
  }
  .zoom .round {
    background: var(--panel);
  }
  .card {
    position: absolute;
    bottom: 12px;
    inset-inline-start: 12px;
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr);
    gap: 10px 14px;
    align-items: center;
    max-width: min(380px, calc(100% - 24px));
    padding: 14px 16px;
    border-radius: var(--radius-panel);
    background: var(--panel);
    box-shadow: 0 4px 18px rgb(0 0 0 / 30%);
  }
  .who {
    display: grid;
  }
  .who span,
  small {
    color: var(--ink-soft);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    grid-column: 1 / -1;
    gap: 8px;
  }
  /* A bar to a year, as high as it was full of music. */
  .years {
    display: flex;
    grid-area: years;
    gap: 4px;
    min-width: 0;
    overflow-x: auto;
  }
  .years button {
    display: grid;
    flex: 1 1 44px;
    grid-template-rows: 34px auto;
    gap: 4px;
    align-items: end;
    min-width: 44px;
    max-width: 90px;
    padding: 6px 4px;
    border-radius: 10px;
    color: var(--ink-soft);
    font-size: var(--size-small);
    font-variant-numeric: tabular-nums;
    text-align: center;
  }
  .years button:hover {
    background: var(--hover);
  }
  .years .all {
    flex: none;
    grid-template-rows: auto;
    align-items: center;
    max-width: none;
    padding-inline: 14px;
  }
  .years [aria-pressed="true"] {
    background: var(--hover);
    color: var(--ink);
    font-weight: 600;
  }
  .years i {
    display: block;
    border-radius: 4px;
    background: color-mix(in oklab, var(--ink) 28%, transparent);
  }
  .years [aria-pressed="true"] i {
    background: var(--accent);
  }
  .areas {
    grid-area: areas;
    min-height: 0;
    overflow-y: auto;
  }
  details .acts {
    padding: 2px 0 8px 22px;
  }
  summary {
    display: flex;
    gap: 10px;
    align-items: center;
    min-height: 38px;
    border-radius: 8px;
    font-weight: 600;
    cursor: pointer;
  }
  summary .cut {
    flex: 1;
  }
  summary i {
    flex: none;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--of);
  }
  summary .new {
    border: 2px solid var(--ink-soft);
    background: none;
  }
  ul {
    margin: 0 0 10px;
    padding: 0 0 0 22px;
    list-style: none;
  }
  li {
    padding: 4px 0;
  }
  li small {
    display: block;
  }
  @media (max-width: 900px) {
    .sheet {
      grid-template: "map" min(62dvh, 640px) "years" auto "areas" auto / minmax(0, 1fr);
      height: auto;
      padding: 0 10px 20px;
    }
    .areas {
      padding: 0 8px;
      overflow: visible;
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
