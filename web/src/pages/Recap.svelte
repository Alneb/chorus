<script lang="ts">
  // A year or a month of listening told back, with a picture of it to keep or send [G-228].
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must } from "../lib/data";
  import { count, span } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { against, aheadOfUtc, called, monthName, monthsOf, yearsSince, type Time } from "../lib/recap";
  import { recapCard, shareCard } from "../lib/recapCard";
  import { href } from "../lib/router.svelte";
  import { latestOut } from "../lib/wrapped";
  import Cover from "../lib/ui/Cover.svelte";
  import Load from "../lib/ui/Load.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  type Recap = Schemas["ListenRecap"];
  interface Row { id: string; to: string; name: string; by: string; cover: string | null | undefined }

  const now = new Date();
  let time: Time = $state({ year: now.getFullYear(), month: null });
  let first: number | null = $state(null);
  let making = $state(false);
  let families = $state(false);

  const load = (t: Time, families: boolean) => async (): Promise<Recap> => {
    const r = must(await api.GET("/api/listens/recap", { params: { query: { year: t.year, utc_offset_minutes: aheadOfUtc(t), families, ...(t.month === null ? {} : { month: t.month }) } } }));
    first = r.first_year ?? null;
    return r;
  };
  // The date is the user's own day, so it is told without a time zone.
  const day = (date: string): string => new Date(`${date}T00:00:00Z`).toLocaleDateString("en-GB", { timeZone: "UTC", weekday: "long", day: "numeric", month: "long" });

  async function share(r: Recap): Promise<void> {
    making = true;
    try {
      const name = called(time);
      await shareCard(await recapCard(name, r), `${name} in music`);
    } finally {
      making = false;
    }
  }

  const artists = (all: Recap["artists"]): Row[] => all.map((h) => ({ id: h.artist.id, to: href({ page: "artist", id: h.artist.id }), name: h.artist.name, by: [count(h.plays, "listen"), ...(h.with === undefined || h.with.length === 0 ? [] : [`with ${h.with.join(", ")}`])].join(", "), cover: h.artist.picture_url }));
  const years = $derived(yearsSince(first, now));
</script>

{#snippet chip(label: string, on: boolean, to: Time)}
  <button type="button" class="quiet small" aria-pressed={on} onclick={() => { time = to; }}>{label}</button>
{/snippet}

{#snippet list(title: string, rows: Row[], round = false)}
  {#if rows.length > 0}
    <section>
      <h2>{title}</h2>
      <ol>
        {#each rows as r (r.id)}<li><Cover url={r.cover} name={r.name} size={56} {round} /><a class="cut" href={r.to}><b>{r.name}</b><small>{r.by}</small></a></li>{/each}
      </ol>
    </section>
  {/if}
{/snippet}

<HistoryHead page="recap">
  {#snippet children()}<a class="wrapped" href="/wrapped">Play your {latestOut(now)} Wrapped</a>{/snippet}
</HistoryHead>
<header>
  {#if years.length > 1}<div role="group" aria-label="Year">{#each years as y (y)}{@render chip(String(y), y === time.year, { year: y, month: null })}{/each}</div>{/if}
  <div role="group" aria-label="Month">
    {@render chip("Whole year", time.month === null, { year: time.year, month: null })}
    {#each monthsOf(time.year, now) as m (m)}{@render chip(monthName(m, "short"), m === time.month, { year: time.year, month: m })}{/each}
  </div>
  <label class="soft"><input type="checkbox" bind:checked={families} /> Bands with the same members together</label>
  <h2>{called(time)}</h2>
</header>

<Load waiting="Loading…" on={changes.history} load={load(time, families)}>
  {#snippet children(r)}
    {#if r.stats.listens === 0}
      <p class="soft none">Nothing was played in {called(time)}.</p>
    {:else}
      {@const beside = against(r.stats.listens, r.before, time)}
      <p class="sum">
        <b>{span(r.stats.heard_ms)}</b> of music: {count(r.stats.listens, "listen")}{beside === "" ? "" : `, ${beside}`},
        to {count(r.stats.songs, "song")} by {count(r.stats.artists, "artist")}.
        {#if r.met_in_all > 0}You heard {count(r.met_in_all, "artist")} for the first time.{/if}
        {#if r.busiest !== null && r.busiest !== undefined}The most on one day was {count(r.busiest.listens, "listen")}, on {day(r.busiest.start)}.{/if}
        {#if r.streak !== null && r.streak !== undefined && r.streak.days > 2}You played something {count(r.streak.days, "day")} in a row, from {day(r.streak.start)}.{/if}
      </p>
      <p class="acts"><button type="button" class="go" disabled={making} onclick={() => { notices.attempt(share(r)); }}>{making ? "Drawing…" : "Share as a picture"}</button></p>
      <div class="lists">
        {@render list("Artists", artists(r.artists), true)}
        {@render list("Albums", r.albums.map((h) => ({ id: h.album.id, to: href({ page: "album", id: h.album.id }), name: h.album.name, by: [h.album.artist ?? "", count(h.plays, "listen")].filter((x) => x !== "").join(" · "), cover: h.album.cover_url })))}
        {@render list("Songs", r.songs.map((h) => ({ id: h.track.id, to: href({ page: "song", id: h.track.recording }), name: h.track.title, by: `${h.track.artist} · ${count(h.plays, "listen")}`, cover: h.track.cover_url })))}
        {@render list("New to you", artists(r.met), true)}
      </div>
    {/if}
  {/snippet}
</Load>

<style>
  .wrapped {
    padding: 11px 20px;
    border-radius: 99px;
    background: #e8361d;
    color: #fff;
    font-weight: 800;
  }
  header {
    padding: 0 var(--side) 4px;
  }
  header h2 {
    margin-top: 14px;
    font-size: 28px;
  }
  label {
    display: flex;
    gap: 8px;
    align-items: center;
    min-height: 44px;
    margin-top: 8px;
  }
  .soft,
  small {
    color: var(--ink-soft);
  }
  [role="group"] {
    display: flex;
    gap: 6px;
    margin-bottom: 8px;
    overflow-x: auto;
    scrollbar-width: none;
  }
  [role="group"] button {
    flex: none;
  }
  [aria-pressed="true"] {
    background: color-mix(in oklab, var(--accent) 26%, var(--panel));
    color: var(--ink);
  }
  .sum {
    max-width: 62ch;
    padding: 8px var(--side) 0;
    font-size: 20px;
    line-height: 1.5;
  }
  .acts,
  .none {
    padding: 14px var(--side);
  }
  .lists {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: 18px 34px;
    padding: 8px var(--side) 28px;
  }
  li {
    display: grid;
    grid-template-columns: 56px 1fr;
    gap: 14px;
    align-items: center;
    padding: 7px 0;
  }
  li small {
    display: block;
  }
  li a:hover b {
    text-decoration: underline;
  }
</style>
