<script lang="ts">
  // A year told as a story, one screen after the other: tap the right side to go on, the left to go back. Only the
  // person themselves sees it; a screen can be sent as a picture.
  import { Portal } from "bits-ui";
  import { api, type Schemas } from "../lib/api/client";
  import { mediaUrl } from "../lib/app";
  import { changes } from "../lib/changes.svelte";
  import { must, mustBeDone } from "../lib/data";
  import { notices } from "../lib/notices.svelte";
  import { shareCard } from "../lib/recapCard";
  import { router } from "../lib/router.svelte";
  import { BORN, readStored, writeStored } from "../lib/stored";
  import { ask } from "../lib/ui/ask.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { pageName } from "../lib/ui/pageName.svelte";
  import { besideReal, bornIn, clocks, guesses, HABITS, latestOut, RACERS, screens, type Screen } from "../lib/wrapped";
  import { wrappedCard } from "../lib/wrappedCard";
  type Year = Schemas["Wrapped"];

  const newest = latestOut(new Date());
  let year = $state(newest);
  let first = $state(newest);
  let at = $state(0);
  let guessed: string | undefined = $state();
  let making = $state(false);
  let card: HTMLElement | undefined = $state();
  let count = $state(0);

  // Kept in this browser only, and forgotten when signing out.
  let born = $state(bornIn(JSON.stringify(readStored(BORN)["year"] ?? 0), newest));
  async function compare(): Promise<void> {
    const typed = await ask.name({ title: "When were you born?", text: "It stays in this browser. Type 0 to forget it.", action: "Compare", what: "Year", name: String(born ?? "") });
    if (typed === undefined) return;
    born = bornIn(typed, year);
    writeStored(BORN, born === undefined ? {} : { year: born });
  }

  const load = (y: number) => async (): Promise<Year | null> => {
    const told = must(await api.GET("/api/wrapped", { params: { query: { year: y, ...clocks(y) } } }));
    count = told === null ? 0 : screens(told).length;
    first = Math.min(first, ...(told?.years ?? []).map((x) => x.year));
    return told;
  };
  const years = $derived(Array.from({ length: newest - first + 1 }, (_, i) => newest - i));

  function tell(y: number): void {
    [year, at, guessed] = [y, 0, undefined];
  }
  const leave = (): void => { router.go({ page: "recap" }); };

  async function share(s: Screen, y: Year): Promise<void> {
    if (card === undefined) return;
    making = true;
    try {
      await shareCard(await wrappedCard(card, `chorus ${String(y.year)}`), `chorus ${String(y.year)} ${s.title}`.replaceAll(/[\\/:*?"<>|]/g, ""));
    } finally {
      making = false;
    }
  }

  async function keep(y: Year): Promise<void> {
    const name = `Your top songs ${String(y.year)}`;
    const made = must(await api.POST("/api/playlists", { body: { name } }));
    mustBeDone(await api.POST("/api/playlists/{id}/entries", { params: { path: { id: made.id } }, body: { recordings: y.most_played, before: null, ids: [] } }));
    changes.saw("playlists");
    router.go({ page: "playlist", id: made.id });
  }

  const ring = (days: number[]): { x1: number; y1: number; x2: number; y2: number }[] => {
    const most = Math.max(1, ...days);
    return days.map((n, i) => {
      const turn = (i / 365) * 2 * Math.PI - Math.PI / 2;
      const [cos, sin, end] = [Math.cos(turn), Math.sin(turn), 52 + 46 * Math.sqrt(n / most)];
      return { x1: 52 * cos, y1: 52 * sin, x2: end * cos, y2: end * sin };
    });
  };
  /** Each artist's plays added up month by month, in a box of 300 by 250. */
  const lines = (y: Year): { points: [number, number][]; colour: string }[] => {
    const most = Math.max(1, ...y.artists.map((a) => a.plays));
    return y.artists.map((a, i) => {
      let sum = 0;
      return { colour: RACERS[i] ?? RACERS[0], points: a.months.map((n, m) => [(m * 300) / Math.max(1, a.months.length - 1), 250 - ((sum += n) / most) * 250]) };
    });
  };

  function key(e: KeyboardEvent): void {
    if (e.target instanceof HTMLSelectElement || ask.question !== undefined) return;
    if (e.key === "ArrowRight") at = Math.min(Math.max(0, count - 1), at + 1);
    else if (e.key === "ArrowLeft") at = Math.max(0, at - 1);
    else if (e.key === "Escape") leave();
  }
</script>

<svelte:window onkeydown={key} />

<Portal>
<div class="room">
  <header>
    <h1 {@attach pageName.is("Wrapped")}>Wrapped</h1>
    {#if years.length > 1}<select aria-label="Year" value={year} onchange={(e) => { tell(Number(e.currentTarget.value)); }}>{#each years as y (y)}<option value={y}>{y}</option>{/each}</select>{/if}
    <button type="button" class="plain" onclick={leave}>Close</button>
  </header>
  <Load waiting="Looking back at your year…" on={year} load={load(year)}>
    {#snippet children(y)}
      {#if y === null}
        <p class="none">You played too little in {year} for a story.</p>
      {:else}
        {@const all = screens(y)}
        {@const s = all[Math.min(at, all.length - 1)]}
        {#if s !== undefined}
          {#key `${String(year)} ${String(at)}`}
            <section bind:this={card} class="card {s.id}" style:--ground={s.ground} style:--text={s.ink} aria-label="Screen {at + 1} of {all.length}">
              {#if s.picture !== undefined}<img class="photo {s.picture.as}" src={mediaUrl(s.picture.url)} alt="" />{/if}
              <div class="in" class:low={s.picture?.as === "top"}>
                {#if s.over !== undefined}<p class="rise">{s.over}</p>{/if}
                <h2 class="rise late" class:long={s.title.length > 26}>{s.title}</h2>
                {#if s.id === "minutes"}
                  <div class="ring">
                    <svg viewBox="-100 -100 200 200" aria-hidden="true">{#each ring(y.days) as l, i (i)}<line {...l} />{/each}</svg>
                    <b>{s.big}<small>minutes</small></b>
                  </div>
                {:else if s.big !== undefined}<b class="big rise later">{s.big}</b>{/if}
                {#if s.id === "guess"}
                  <div class="choices">
                    {#each guesses(y) as g (g.track.recording)}
                      <button type="button" class:yes={guessed !== undefined && g === y.songs[0]} class:no={guessed !== undefined && g !== y.songs[0]} disabled={guessed !== undefined} onclick={() => { guessed = g.track.recording; }}>{g.track.title}<small>{g.track.artist}</small></button>
                    {/each}
                  </div>
                {/if}
                {#if s.id === "race"}
                  <svg class="race" viewBox="-6 -8 312 282" role="img" aria-label="Plays added up month by month">
                    {#each [0, 0.5, 1] as h (h)}<line class="grid" x1="0" x2="300" y1={250 - h * 250} y2={250 - h * 250} />{/each}
                    {#each Array.from("JFMAMJJASON") as m, i (i)}<text x={i * 30} y="270">{m}</text>{/each}
                    {#each lines(y) as l, i (i)}
                      {@const end = l.points.at(-1)}
                      <path pathLength="1" d="M{l.points.map((p) => p.join(" ")).join("L")}" stroke={l.colour} />
                      {#if end !== undefined}<circle cx={end[0]} cy={end[1]} r="5.5" fill={l.colour} />{/if}
                    {/each}
                  </svg>
                {/if}
                {#if s.id === "age" && born !== undefined && y.age}<p class="rise later"><b>{besideReal(y.age.age, born, year)}</b></p>{/if}
                {#if s.text !== undefined}<p class="rise later">{s.text}</p>{/if}
                {#if s.rows !== undefined}
                  <ul class="rise later">{#each s.rows as r, i (i)}<li class:strong={r.strong}>{#if r.dot !== undefined}<i style:background={r.dot}></i>{/if}<span><b>{r.name}</b>{#if r.by !== undefined}<small>{r.by}</small>{/if}</span>{#if r.count !== undefined}<em>{r.count}</em>{/if}</li>{/each}</ul>
                {/if}
                {#if s.id === "personality" && y.personality}
                  <div class="habits">
                    {#each HABITS as [key, left, right] (key)}
                      <div><b>{left}</b><b>{right}</b><span role="meter" aria-valuemin="0" aria-valuemax="1" aria-valuenow={y.personality.is[key]} aria-label="{left} or {right}"></span><i style:left="{y.personality.is[key] * 100}%"></i></div>
                    {/each}
                  </div>
                {/if}
                {#if s.id === "hours" && y.morning}
                  <div class="morning">
                    <p>With breakfast</p>
                    <h2 class="rise later" class:long={(y.morning.artists[0]?.name.length ?? 0) > 26}>{y.morning.artists[0]?.name}</h2>
                    <p>{y.morning.plays.toLocaleString("en")} plays between six and eleven, {y.morning.theirs.toLocaleString("en")} of them theirs.</p>
                  </div>
                {/if}
                {#if s.id === "end"}
                  <div class="sums">
                    <div><b>Artists</b>{#each y.artists as a (a.artist.id)}<span>{a.artist.name}</span>{/each}</div>
                    <div><b>Songs</b>{#each y.songs as x (x.track.recording)}<span>{x.track.title}</span>{/each}</div>
                    <div><strong>{y.minutes.toLocaleString("en")}</strong><span>minutes</span></div>
                    {#if y.personality}<div><strong>{y.personality.name}</strong>{#if y.age}<span>listening age {y.age.age}</span>{/if}</div>{/if}
                  </div>
                {/if}
                {#if s.foot !== undefined}
                  <p class="foot" aria-live="polite">{s.id !== "guess" || guessed === undefined ? s.foot : guessed === y.songs[0]?.track.recording ? "Right. You know yourself." : `It was ${y.songs[0]?.track.title ?? ""}.`}</p>
                {/if}
              </div>
              <b class="mark" data-mark aria-hidden="true"></b>
              <div class="bars" data-unshared aria-hidden="true">{#each all as part, i (part.id + String(i))}<i class:done={i <= at}></i>{/each}</div>
              <button type="button" class="back" data-unshared aria-label="Back" disabled={at === 0} onclick={() => { at--; }}></button>
              <button type="button" class="on" data-unshared aria-label="Next" disabled={at >= all.length - 1} onclick={() => { at++; }}></button>
            </section>
          {/key}
          <p class="acts">
            {#if s.id !== "guess"}<button type="button" class="plain" disabled={making} onclick={() => { notices.attempt(share(s, y)); }}>{making ? "Drawing…" : "Share this screen"}</button>{/if}
            {#if s.id === "age"}<button type="button" class="plain" onclick={() => { notices.attempt(compare()); }}>{born === undefined ? "Compare with my age" : "Change my age"}</button>{/if}
            {#if s.id === "end"}<button type="button" class="plain" onclick={() => { notices.attempt(keep(y)); }}>Make a playlist of your top {y.most_played.length}</button><button type="button" class="plain" onclick={() => { tell(year); }}>Again</button>{/if}
          </p>
        {/if}
      {/if}
    {/snippet}
  </Load>
</div>
</Portal>

<style>
  /* A room of its own, with its own colours: the story isn't a page of the library. */
  .room {
    position: fixed;
    z-index: 32;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 10px 12px max(10px, env(safe-area-inset-bottom));
    overflow: auto;
    background: #0d0817;
    color: #fff;
  }
  header {
    display: flex;
    gap: 14px;
    align-items: center;
    width: min(440px, 100%);
    padding: 4px 0 10px;
  }
  h1 {
    flex: 1;
    font-size: 20px;
  }
  select,
  .plain {
    min-height: 40px;
    padding: 0 16px;
    border: 0;
    border-radius: 99px;
    background: #2a1f44;
    color: #fff;
    font: inherit;
    font-weight: 600;
  }
  .none {
    margin: auto;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    justify-content: center;
    min-height: 40px;
    margin: 12px 0 0;
  }
  .card {
    container-type: inline-size;
    position: relative;
    isolation: isolate;
    flex: none;
    width: min(94vw, 440px, calc((100dvh - 150px) * 0.5625));
    aspect-ratio: 9 / 16;
    overflow: hidden;
    border-radius: 22px;
    background: var(--ground);
    color: var(--text);
  }
  .in {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    gap: 3cqw;
    padding: 12cqw 7cqw 8cqw;
  }
  .in.low {
    padding-top: 94cqw;
  }
  .in p {
    margin: 0;
    font-size: 4.5cqw;
    line-height: 1.3;
    text-wrap: pretty;
  }
  h2 {
    margin: 0;
    font: 900 14.5cqw / 0.92 var(--font-title);
    letter-spacing: -0.045em;
    overflow-wrap: anywhere;
    text-wrap: balance;
  }
  h2.long {
    font-size: 10cqw;
  }
  .big {
    margin: auto -1cqw;
    font: 900 40cqw / 0.82 var(--font-title);
    letter-spacing: -0.065em;
  }
  .age .big {
    order: -1;
    margin: 4cqw -3cqw;
    font-size: 72cqw;
  }
  .age h2 {
    font-size: 8.6cqw;
    letter-spacing: -0.03em;
  }
  .age .in > p:first-child {
    order: -2;
  }
  .age .in > p:last-child {
    margin-top: auto;
  }
  .photo {
    position: absolute;
    z-index: -1;
    object-fit: cover;
  }
  .photo.disc {
    right: -18%;
    bottom: 6%;
    width: 86%;
    aspect-ratio: 1;
    border-radius: 50%;
  }
  .photo.top {
    inset: 0 0 auto;
    width: 100%;
    height: 50%;
  }
  .photo.bottom {
    inset: auto 0 0;
    width: 100%;
    height: 54%;
    object-position: 50% 20%;
  }
  .photo.middle {
    top: 33cqw;
    left: 7cqw;
    width: 86cqw;
    height: 56cqw;
    border-radius: 3cqw;
  }
  .ring {
    position: relative;
    margin: auto -4cqw;
  }
  .ring line {
    stroke: currentColor;
    stroke-width: 1;
  }
  .ring b {
    position: absolute;
    inset: 0;
    display: grid;
    place-content: center;
    font: 900 12.5cqw / 0.95 var(--font-title);
    letter-spacing: -0.05em;
    text-align: center;
  }
  .ring small {
    font: 500 3.8cqw var(--font-text);
    letter-spacing: 0;
  }
  .choices {
    position: relative;
    z-index: 3;
    display: grid;
    gap: 2.4cqw;
    margin-top: 4cqw;
  }
  .choices button {
    padding: 3.2cqw 4.4cqw;
    border: 0;
    border-radius: 3.4cqw;
    background: #1a1030;
    color: #fff;
    font: 700 4.5cqw / 1.2 var(--font-text);
    text-align: left;
    opacity: 1;
  }
  .choices small {
    display: block;
    font-size: 3.5cqw;
    font-weight: 500;
  }
  .choices .yes {
    background: #fff;
    color: #1a1030;
  }
  .choices .no {
    background: #4a2ba8;
  }
  .race path {
    fill: none;
    stroke-width: 3;
    stroke-linejoin: round;
    stroke-linecap: round;
  }
  .race circle {
    stroke: var(--ground);
    stroke-width: 2;
  }
  .race .grid {
    stroke: #fff;
    stroke-opacity: 0.14;
  }
  .race text {
    fill: #cfc6e2;
    font-size: 11px;
    text-anchor: middle;
  }
  ul {
    display: grid;
    gap: 1.8cqw;
    margin: 2cqw 0 0;
    padding: 0;
    font-size: 4.1cqw;
    list-style: none;
  }
  .years ul,
  .came_back ul {
    margin-top: auto;
    margin-bottom: auto;
  }
  .came_back ul {
    gap: 6cqw;
  }
  li {
    display: flex;
    gap: 2.6cqw;
    align-items: baseline;
  }
  li i {
    align-self: center;
    width: 3.2cqw;
    height: 3.2cqw;
    border-radius: 50%;
  }
  li span {
    flex: 1;
  }
  li small {
    display: block;
    font-size: 4cqw;
    line-height: 1.3;
  }
  li em {
    font-style: normal;
    font-variant-numeric: tabular-nums;
  }
  li.strong > span > b {
    font: 800 6cqw / 1.1 var(--font-title);
    letter-spacing: -0.03em;
  }
  .card small {
    color: inherit;
  }
  .first li.strong > span > b,
  .unusual li.strong > span > b {
    font-size: 9cqw;
  }
  .years li.strong > span > b {
    font-size: 5cqw;
  }
  .foot {
    margin-top: auto !important;
  }
  .habits {
    display: grid;
    gap: 5cqw;
    margin-top: auto;
    font-size: 3.7cqw;
  }
  .habits div {
    position: relative;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 1.6cqw 0;
  }
  .habits b:nth-of-type(2) {
    text-align: right;
  }
  .habits span {
    grid-column: 1 / 3;
    height: 1.6cqw;
    border-radius: 9px;
    background: color-mix(in srgb, var(--text) 22%, transparent);
  }
  .habits i {
    position: absolute;
    bottom: -1.7cqw;
    width: 5cqw;
    height: 5cqw;
    border: 0.7cqw solid var(--ground);
    border-radius: 50%;
    background: var(--text);
    translate: -50% 0;
  }
  .morning {
    position: absolute;
    inset: 50% 0 0;
    display: flex;
    flex-direction: column;
    gap: 3cqw;
    padding: 7cqw;
    background: #ffb52e;
    color: #2a1200;
  }
  .sums {
    display: grid;
    flex: 1;
    grid-template-columns: 1fr 1fr;
    gap: 4cqw;
    margin-top: 64cqw;
    font-size: 3.7cqw;
    line-height: 1.25;
  }
  .sums div {
    display: flex;
    flex-direction: column;
    gap: 1.2cqw;
    min-width: 0;
  }
  .sums div:nth-child(n + 3) {
    justify-content: flex-end;
  }
  .sums strong {
    font: 900 8cqw / 1 var(--font-title);
    letter-spacing: -0.04em;
  }
  /* Only on a picture that is sent: it says where it came from. */
  .mark {
    position: absolute;
    top: 3.4cqw;
    right: 7cqw;
    left: 7cqw;
    font-size: 3.6cqw;
  }
  .song .mark {
    color: #fff;
    text-shadow: 0 0 1.4cqw #000;
  }
  .bars {
    position: absolute;
    top: 3cqw;
    right: 4cqw;
    left: 4cqw;
    display: flex;
    gap: 3px;
  }
  .bars i {
    flex: 1;
    height: 3px;
    border-radius: 9px;
    background: currentColor;
    opacity: 0.3;
  }
  .bars .done {
    opacity: 1;
  }
  .back,
  .on {
    position: absolute;
    z-index: 2;
    top: 0;
    bottom: 0;
    border: 0;
    background: none;
  }
  .back {
    left: 0;
    width: 34%;
  }
  .on {
    right: 0;
    width: 66%;
  }
  .back:focus-visible,
  .on:focus-visible {
    outline: 3px solid currentColor;
    outline-offset: -6px;
  }
  @media (prefers-reduced-motion: no-preference) {
    .rise {
      animation: rise 0.7s cubic-bezier(0.2, 0.9, 0.2, 1) both;
    }
    .late {
      animation-delay: 0.2s;
    }
    .later {
      animation-delay: 0.5s;
    }
    .race path {
      stroke-dasharray: 1;
      animation: draw 2.4s 0.3s ease-in-out both;
    }
    .race circle {
      animation: rise 0.4s 2.6s both;
    }
    .photo.disc {
      animation: spin 24s linear infinite;
    }
  }
  @keyframes rise {
    from {
      opacity: 0;
      translate: 0 9cqw;
    }
  }
  @keyframes draw {
    from {
      stroke-dashoffset: 1;
    }
    to {
      stroke-dashoffset: 0;
    }
  }
  @keyframes spin {
    to {
      rotate: 360deg;
    }
  }
</style>
