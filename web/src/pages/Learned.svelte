<script lang="ts">
  // What the radio has learned from the plays, and the ways to change it (docs/design/RADIO.md): everybody on a line
  // from less to more, the often played larger. One is pulled to where it should be, or pressed.
  import { untrack } from "svelte";
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must, mustBeDone } from "../lib/data";
  import { marks, type Target } from "../lib/marks.svelte";
  import { notices } from "../lib/notices.svelte";
  import { href } from "../lib/router.svelte";
  import { asks, field } from "../lib/tasteField";
  import { named, nameOf } from "../lib/tasteMap";
  import Cover from "../lib/ui/Cover.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import To from "../lib/ui/To.svelte";
  type Taste = Schemas["TasteDto"];
  type Hidden = Schemas["HiddenDto"];

  const SAYS = [[-1, "Less"], [0, "By my plays"], [1, "More"]] as const;

  let taste: Taste | undefined = $state.raw();
  const read = async (): Promise<void> => { taste = must(await api.GET("/api/taste")); };

  /** Pressed: an artist's id, or a genre's name. */
  let chosen: string | undefined = $state();
  const artist = $derived(taste?.artists.find((a) => a.id === chosen));
  const genre = $derived(taste?.genres.find((g) => g.name === chosen));

  let wide = $state(0);
  /** On a phone the line goes down the page, with more at its top. */
  const upright = $derived(wide < 640);
  const PHONE_LONG = 460;
  const stand = $derived(field((taste?.artists ?? []).map((a) => ({ lean: a.lean, plays: a.heard + a.skipped })), upright ? PHONE_LONG : wide, upright ? wide : 400));
  const spots = $derived(stand.spots.map((s) => (upright ? { x: s.y, y: stand.long - s.x, r: s.r } : s)));
  const high = $derived(upright ? stand.long : 400);
  /** The names that have room, those of the large ones first. */
  const names = $derived.by(() => {
    const all = (taste?.artists ?? []).map((a, i) => ({ ...(spots[i] ?? { x: 0, y: 0, r: 0 }), name: a.name, i })).sort((a, b) => b.r - a.r);
    const at = named(all.map((c) => nameOf(c, 1)), spots, { x: 0, y: 0, w: wide, h: high }, 1);
    return all.flatMap((c, nth) => { const p = at.get(nth); return p === undefined ? [] : [{ ...p, name: c.name, i: c.i }]; });
  });

  /** One pulled along by the mouse: a finger scrolls the page. */
  let pulled: { id: string; x: number; y: number; dx: number; dy: number } | undefined = $state();
  const share = $derived.by(() => {
    if (pulled === undefined) return undefined;
    const i = untrack(() => taste?.artists.findIndex((a) => a.id === pulled?.id) ?? -1);
    const s = spots[i];
    return s === undefined ? undefined : upright ? 1 - (s.y + pulled.dy) / high : (s.x + pulled.dx) / wide;
  });
  function pull(e: PointerEvent, id: string): void {
    if (e.pointerType !== "mouse" || e.button !== 0) return;
    if (e.currentTarget instanceof HTMLElement) e.currentTarget.setPointerCapture(e.pointerId);
    pulled = { id, x: e.clientX, y: e.clientY, dx: 0, dy: 0 };
  }
  function pulling(e: PointerEvent): void {
    if (pulled !== undefined) pulled = { ...pulled, dx: e.clientX - pulled.x, dy: e.clientY - pulled.y };
  }
  function letGo(a: Taste["artists"][number]): void {
    const [was, at] = [pulled, share];
    pulled = undefined;
    if (was === undefined || at === undefined || Math.hypot(was.dx, was.dy) < 6) return;
    const to = asks(at);
    if (to !== a.say) notices.attempt(sayArtist(a.id, to));
  }

  async function sayArtist(id: Schemas["ArtistUid"], say: number): Promise<void> {
    mustBeDone(await api.PUT("/api/taste/artists/{id}", { params: { path: { id } }, body: { say } }));
    await read();
  }
  async function forget(id: Schemas["ArtistUid"], name: string): Promise<void> {
    mustBeDone(await api.DELETE("/api/taste/artists/{id}", { params: { path: { id } } }));
    notices.say(`Starting again with ${name}. The plays stay in your history.`);
    await read();
  }
  async function sayGenre(genre: string, say: number): Promise<void> {
    mustBeDone(await api.PUT("/api/taste/genres", { body: { genre, say } }));
    await read();
  }
  async function bringBack(h: Hidden): Promise<void> {
    const it: Target = h.kind === "artist" ? { kind: "artist", id: h.id } : { kind: "recording", id: h.id };
    marks.turnAway(it, false);
    await marks.told(it);
    await read();
  }

  const plays = (heard: number, skipped: number): string =>
    [heard > 0 ? `${heard.toLocaleString()} heard` : "", skipped > 0 ? `${skipped.toLocaleString()} skipped` : ""].filter((x) => x !== "").join(" · ");
  const asked = (say: number): string => (say > 0 ? "You asked for more" : say < 0 ? "You asked for less" : "");
</script>

{#snippet choice(say: number, name: string, set: (to: number) => void)}
  <div class="segments" role="group" aria-label="How much of {name}">
    {#each SAYS as [value, label] (value)}<button type="button" aria-pressed={say === value} onclick={() => { set(value); }}>{label}</button>{/each}
  </div>
{/snippet}

<HistoryHead page="learned" />
<Load waiting="Loading…" on={changes.history} load={read}>
  {#if taste !== undefined}
    <div class="page">
      {#if taste.hidden.length > 0}
        <section>
          <h2>Never played again</h2>
          <p class="about">Songs and artists you turned away. They still play when you pick them.</p>
          <div class="genres">
            {#each taste.hidden as h (`${h.kind}:${h.id}`)}
              <span class="away">
                {#if h.kind === "artist"}<To to={{ page: "artist", id: h.id }} cut>{h.name}</To>{:else}<To to={{ page: "song", id: h.id }} cut>{h.title}</To><small class="cut">{h.artist}</small>{/if}
                <button type="button" class="quiet small" onclick={() => { notices.attempt(bringBack(h)); }}>Play again</button>
              </span>
            {/each}
          </div>
        </section>
      {/if}
      {#if taste.artists.length > 0}
        <p class="about">What you finish moves an artist towards more, what you skip towards less, and the large ones you played most. Press one to change it{upright ? "" : ", or pull it to where you want it"}.</p>
        <div class="field" class:upright bind:clientWidth={wide} style:height="{high}px">
          <span class="end less" class:on={share !== undefined && asks(share) < 0}>Less</span>
          <span class="end more" class:on={share !== undefined && asks(share) > 0}>More</span>
          {#each taste.artists as a, i (a.id)}
            {@const s = spots[i]}
            {@const by = pulled?.id === a.id ? pulled : undefined}
            {#if s !== undefined && wide > 0}
              <button type="button" class="one" class:set={a.say !== 0} class:chosen={chosen === a.id} class:pulled={by !== undefined}
                style:left="{s.x - s.r + (by?.dx ?? 0)}px" style:top="{s.y - s.r + (by?.dy ?? 0)}px" style:width="{2 * s.r}px"
                aria-label="{a.name}: {plays(a.heard, a.skipped) || asked(a.say)}" title={a.name} aria-pressed={chosen === a.id}
                onpointerdown={(e) => { pull(e, a.id); }} onpointermove={pulling} onpointerup={() => { letGo(a); }} onpointercancel={() => { pulled = undefined; }}
                onclick={() => { chosen = chosen === a.id ? undefined : a.id; }}>
                <Cover url={a.picture_url} name={a.name} size={2 * s.r} round />
              </button>
            {/if}
          {/each}
          {#each names as n (n.i)}{#if pulled?.id !== taste.artists[n.i]?.id}<span class="name" aria-hidden="true" style:left="{n.x}px" style:top="{n.y}px">{n.name}</span>{/if}{/each}
        </div>
      {/if}
      {#if taste.genres.length > 0}
        <section>
          <h2>Genres</h2>
          <div class="genres">
            {#each taste.genres.toSorted((a, b) => b.lean - a.lean) as g (g.name)}
              <button type="button" class:set={g.say !== 0} aria-pressed={chosen === g.name} style:--lean="{Math.round(Math.min(1, Math.abs(g.lean)) * 60)}%" class:down={g.lean < 0} onclick={() => { chosen = chosen === g.name ? undefined : g.name; }}>{g.name}</button>
            {/each}
          </div>
        </section>
      {/if}
      {#if taste.artists.length === 0 && taste.hidden.length === 0 && taste.genres.length === 0}
        <p><small>Nothing yet. Listen for a while and it shows up here.</small></p>
      {/if}
    </div>
    {#if artist !== undefined || genre !== undefined}
      <div class="card" role="status">
        {#if artist !== undefined}
          {@const a = artist}
          <Cover url={a.picture_url} name={a.name} size={52} round />
          <span class="who"><To to={{ page: "artist", id: a.id }} cut>{a.name}</To><small>{plays(a.heard, a.skipped) || asked(a.say)}</small></span>
          <button type="button" class="round" aria-label="Close" onclick={() => { chosen = undefined; }}><Icon name="close" size={18} /></button>
          {@render choice(a.say, a.name, (to) => { notices.attempt(sayArtist(a.id, to)); })}
          <div class="acts">
            {#if a.heard > 0}<a class="quiet small" href={href({ page: "history", find: `"${a.name.replaceAll('"', "")}"` })}>See these plays</a>{/if}
            <button type="button" class="quiet small" title="What was heard so far no longer counts" onclick={() => { chosen = undefined; notices.attempt(forget(a.id, a.name)); }}>Forget what was heard</button>
          </div>
        {:else if genre !== undefined}
          {@const g = genre}
          <span class="who first"><b class="cut">{g.name}</b><small>{plays(g.heard, g.skipped) || asked(g.say)}</small></span>
          <button type="button" class="round" aria-label="Close" onclick={() => { chosen = undefined; }}><Icon name="close" size={18} /></button>
          {@render choice(g.say, g.name, (to) => { notices.attempt(sayGenre(g.name, to)); })}
        {/if}
      </div>
    {/if}
  {/if}
</Load>

<style>
  .page {
    display: grid;
    gap: 22px;
    padding: 4px var(--side) 28px;
  }
  .about {
    max-width: 76ch;
    margin: 0;
    color: var(--ink-soft);
  }
  h2 + .about {
    margin-bottom: 10px;
  }
  h2 {
    margin: 0 0 10px;
  }
  small {
    color: var(--ink-soft);
  }
  .field {
    position: relative;
    overflow: hidden;
    border-radius: var(--radius-panel);
    background: linear-gradient(to right, light-dark(oklch(0.88 0.03 250), oklch(0.24 0.035 250)), var(--hover) 50%, color-mix(in oklab, var(--accent) 26%, var(--panel)));
  }
  .upright {
    background: linear-gradient(to top, light-dark(oklch(0.88 0.03 250), oklch(0.24 0.035 250)), var(--hover) 50%, color-mix(in oklab, var(--accent) 26%, var(--panel)));
  }
  .end {
    position: absolute;
    bottom: 10px;
    color: var(--ink-soft);
    font-weight: 700;
    pointer-events: none;
  }
  .end.on {
    color: var(--ink);
  }
  .less {
    left: 14px;
  }
  .more {
    right: 14px;
  }
  .upright .more {
    top: 10px;
    bottom: auto;
  }
  .one {
    position: absolute;
    aspect-ratio: 1;
    padding: 0;
    border-radius: 50%;
    cursor: grab;
    transition: left 0.35s ease, top 0.35s ease, scale 0.12s ease;
  }
  .one:hover {
    scale: 1.08;
  }
  .set {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .chosen {
    outline: 3px solid var(--ink);
    outline-offset: 1px;
  }
  .pulled {
    z-index: 2;
    cursor: grabbing;
    transition: none;
  }
  .name {
    position: absolute;
    font-size: 12px;
    line-height: 1.25;
    text-shadow: 0 0 3px var(--panel), 0 0 3px var(--panel);
    white-space: nowrap;
    pointer-events: none;
    translate: -50%;
  }
  .genres {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .genres > button {
    min-height: 40px;
    padding: 6px 16px;
    border-radius: 20px;
    background: color-mix(in oklab, var(--accent) var(--lean), var(--hover));
  }
  .genres > .down {
    background: color-mix(in oklab, light-dark(oklch(0.78 0.06 250), oklch(0.42 0.07 250)) var(--lean), var(--hover));
  }
  .genres > [aria-pressed="true"] {
    outline: 2px solid var(--ink);
  }
  .away {
    display: flex;
    gap: 10px;
    align-items: center;
    max-width: 100%;
    padding: 5px 6px 5px 16px;
    border-radius: 22px;
    background: var(--hover);
  }
  .card {
    position: sticky;
    bottom: 14px;
    z-index: 3;
    display: grid;
    grid-template-columns: 52px minmax(0, 1fr) auto;
    gap: 12px 14px;
    align-items: center;
    width: min(420px, 100% - 24px);
    margin: 0 auto 14px;
    padding: 14px 16px;
    border-radius: var(--radius-panel);
    background: var(--panel);
    box-shadow: 0 4px 24px rgb(0 0 0 / 45%);
  }
  .who {
    display: grid;
    min-width: 0;
    font-weight: 600;
  }
  .who small {
    font-weight: 400;
  }
  .first {
    grid-column: 1 / 3;
  }
  .card .segments,
  .card .acts {
    grid-column: 1 / -1;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  @media (prefers-reduced-motion: reduce) {
    .one {
      transition: none;
    }
  }
</style>
