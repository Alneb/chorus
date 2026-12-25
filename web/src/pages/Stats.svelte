<script lang="ts">
  // What the listens add up to, over a time the user picks.
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must } from "../lib/data";
  import { count, span } from "../lib/format";
  import { href } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  type Stats = Schemas["ListenStats"];
  interface Bar { label: string; tip: string; n: number }

  const TIMES: [number | undefined, string][] = [[7, "Week"], [30, "Month"], [365, "Year"], [undefined, "All time"]];
  let days: number | undefined = $state(30);
  /** The bar last touched: a finger can't rest on one to be told. */
  let told: { chart: string; tip: string } | undefined = $state();

  const lately = (d: number | undefined): { days?: number } => (d === undefined ? {} : { days: d });
  const of = (d: number | undefined): (() => Promise<Stats>) => async () =>
    must(await api.GET("/api/listens/stats", { params: { query: { ...lately(d), utc_offset_minutes: -new Date().getTimezoneOffset() } } }));
  const most = (d: number | undefined): { params: { query: { by: "most"; days?: number; limit: number } } } => ({ params: { query: { by: "most", ...lately(d), limit: 10 } } });
  const songs = async (query: { by: "most" | "skipped"; days?: number; limit: number; owned?: boolean }): Promise<Schemas["HeardSong"][]> =>
    must(await api.GET("/api/listens/songs", { params: { query } }));

  const artists = async (d: number | undefined): Promise<Schemas["HeardArtist"][]> => must(await api.GET("/api/listens/artists", { params: { query: { ...most(d).params.query, families } } }));

  /** Bands that share a member, and their members, counted as one. */
  let families = $state(false);

  const inMonths = (s: Stats): boolean => s.step === "month";
  const dated = (s: Stats): Bar[] => s.over_time.map((p) => {
    // The date is the user's own day, so it is read and told without a time zone.
    const at = new Date(`${p.start}T00:00:00Z`);
    const say = (o: Intl.DateTimeFormatOptions): string => at.toLocaleDateString("en-GB", { timeZone: "UTC", ...o });
    return inMonths(s)
      ? { label: at.getUTCMonth() === 0 ? String(at.getUTCFullYear()) : "", tip: say({ month: "long", year: "numeric" }), n: p.listens }
      : { label: s.over_time.length <= 7 ? say({ weekday: "short" }) : at.getUTCDay() === 1 ? say({ day: "numeric", month: "short" }) : "", tip: say({ weekday: "long", day: "numeric", month: "long" }), n: p.listens };
  });
  const hourly = (s: Stats): Bar[] => s.by_hour.map((n, h) => ({ label: h % 6 === 0 ? `${String(h)}:00` : "", tip: `${String(h)}:00 to ${String(h + 1)}:00`, n }));
</script>

{#snippet chart(title: string, bars: Bar[])}
  {@const top = Math.max(1, ...bars.map((b) => b.n))}
  <figure>
    <figcaption><h2>{title}</h2><small aria-hidden={told?.chart === title}>{told?.chart === title ? told.tip : `at most ${count(Math.max(0, ...bars.map((b) => b.n)), "listen")}`}</small></figcaption>
    <ol class="bars">
      {#each bars as b (b.tip)}<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions --><li title="{b.tip}: {count(b.n, "listen")}" onclick={() => { told = { chart: title, tip: `${b.tip}: ${count(b.n, "listen")}` }; }}><span class="bar" style:height="{String((100 * b.n) / top)}%"></span><small aria-hidden="true">{b.label}</small><span class="read">{b.tip}: {count(b.n, "listen")}</span></li>{/each}
    </ol>
  </figure>
{/snippet}

{#snippet ranked(title: string, rows: { id: string; to: string; name: string; by: string; plays: number; cover: string | null | undefined }[], round = false, times = "play")}
  {@const top = rows[0]?.plays ?? 1}
  <section>
    <h2>{title}</h2>
    {#if round}<label class="soft"><input type="checkbox" bind:checked={families} /> Bands with the same members together</label>{/if}
    <ol>
      {#each rows as r (r.id)}
        <li class="row"><span class="pic"><Cover url={r.cover} name={r.name} size={40} {round} /></span><a class="cut" href={r.to}><b>{r.name}</b>{#if r.by !== ""}<small>{` · ${r.by}`}</small>{/if}</a><small>{count(r.plays, times)}</small><span class="share" style:width="{String((100 * r.plays) / top)}%"></span></li>
      {:else}<li class="soft">Nothing yet.</li>{/each}
    </ol>
  </section>
{/snippet}

<HistoryHead page="stats" />
<div class="times" role="group" aria-label="Which time">
  {#each TIMES as [d, name] (name)}<button type="button" class="quiet small" aria-pressed={days === d} onclick={() => { days = d; told = undefined; }}>{name}</button>{/each}
</div>
  <Load waiting="Loading…" on={changes.history} load={of(days)}>
    {#snippet children(s)}
      {#if s.listens === 0}<p class="soft none">Nothing was played then.</p>{:else}
      <dl>
        <div><dt>Listens</dt><dd>{s.listens.toLocaleString()}</dd></div>
        <div><dt>Time</dt><dd>{span(s.heard_ms)}</dd></div>
        <div><dt>Different songs</dt><dd>{s.songs.toLocaleString()}</dd></div>
        <div><dt>Different artists</dt><dd>{s.artists.toLocaleString()}</dd></div>
        {#if (s.skipped ?? 0) > 0}<div><dt>Skipped early</dt><dd>{(s.skipped ?? 0).toLocaleString()}</dd></div>{/if}
      </dl>
      {@render chart(inMonths(s) ? "Month by month" : "Day by day", dated(s))}
      {@render chart("Time of day", hourly(s))}
      {/if}
    {/snippet}
  </Load>
  <div class="tops">
    <Load on={changes.history} load={() => artists(days)}>{#snippet children(all)}{@render ranked("Artists", all.map((h) => ({ id: h.artist.id, to: href({ page: "artist", id: h.artist.id }), name: h.artist.name, by: h.with === undefined || h.with.length === 0 ? "" : `with ${h.with.join(", ")}`, plays: h.plays, cover: h.artist.picture_url })), true)}{/snippet}</Load>
    <Load on={changes.history} load={async () => must(await api.GET("/api/listens/albums", most(days)))}>{#snippet children(all)}{@render ranked("Albums", all.map((h) => ({ id: h.album.id, to: href({ page: "album", id: h.album.id }), name: h.album.name, by: h.album.artist ?? "", plays: h.plays, cover: h.album.cover_url })))}{/snippet}</Load>
    {#each [["Songs", {}, "play"], ["Played, but not in the library", { owned: false }, "play"], ["Skipped the most", { by: "skipped" }, "skip"]] as const as [title, which, times] (title)}
      <Load on={changes.history} load={() => songs({ ...most(days).params.query, ...which })}>{#snippet children(all)}{@render ranked(title, all.map((h) => ({ id: h.track.id, to: href({ page: "song", id: h.track.recording }), name: h.track.title, by: h.track.artist, plays: h.plays, cover: h.track.cover_url })), false, times)}{/snippet}</Load>
    {/each}
  </div>

<style>
  .times {
    display: flex;
    gap: 6px;
    padding: 0 28px 14px;
    white-space: nowrap;
  }
  .times [aria-pressed="true"] {
    background: color-mix(in oklab, var(--accent) 26%, var(--panel));
    color: var(--ink);
  }
  dl {
    display: flex;
    flex-wrap: wrap;
    gap: 14px 44px;
    padding: 4px 28px 18px;
  }
  dt,
  .soft {
    color: var(--ink-soft);
  }
  .none {
    padding: 4px 28px 18px;
  }
  dd {
    font-size: 26px;
    font-weight: 700;
  }
  figure {
    margin: 0;
    padding: 8px 28px 18px;
  }
  figcaption {
    display: flex;
    gap: 12px;
    align-items: baseline;
    margin-bottom: 10px;
  }
  .bars {
    display: flex;
    gap: 2px;
    align-items: flex-end;
    height: 150px;
    padding-bottom: 20px;
  }
  .bars li {
    position: relative;
    display: flex;
    flex: 1 1 0;
    align-items: flex-end;
    min-width: 2px;
    max-width: 60px;
    height: 100%;
    border-bottom: 1px solid var(--line);
  }
  .bar {
    width: 100%;
    border-radius: 3px 3px 0 0;
    background: var(--accent);
  }
  .bars li:hover {
    background: var(--hover);
  }
  .bars small {
    position: absolute;
    top: calc(100% + 3px);
    left: 0;
    white-space: nowrap;
  }
  /* At the end of a long chart a date grows to the left, or the edge would cut it. */
  .bars li:nth-child(n + 12):nth-last-child(-n + 3) small {
    right: 0;
    left: auto;
  }
  .read {
    position: absolute;
    overflow: hidden;
    width: 1px;
    height: 1px;
    clip-path: inset(50%);
  }
  .tops {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 18px 34px;
    padding: 8px 28px 28px;
  }
  .row {
    display: grid;
    grid-template-columns: 40px 1fr auto;
    gap: 4px 12px;
    align-items: center;
    padding: 8px 0 5px;
  }
  .row a:hover {
    text-decoration: underline;
  }
  label {
    display: flex;
    gap: 8px;
    align-items: center;
    min-height: 44px;
  }
  .share {
    grid-column: 1 / -1;
    height: 3px;
    border-radius: 2px;
    background: var(--accent);
  }
  @media (max-width: 720px) {
    .times,
    .none,
    dl,
    figure,
    .tops {
      padding-inline: 18px;
    }
    dl {
      display: grid;
      grid-template-columns: 1fr 1fr;
    }
  }
</style>
