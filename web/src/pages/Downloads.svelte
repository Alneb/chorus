<script lang="ts">
  // The Downloads page (owner, 2026-12-14): the queue with the song being fetched now, failures
  // with their reason and retry, and the history. The server pushes the song being fetched and says
  // when the list changed (lib/downloading); nothing is asked for on a timer.
  import { api, type Schemas } from "../lib/api/client";
  import { must } from "../lib/data";
  import { again, clear, formatLabel, forget, STEPS } from "../lib/downloads";
  import { amount, elapsed, left, progress } from "../lib/downloadProgress";
  import { downloading } from "../lib/downloading.svelte";
  import { count, size } from "../lib/format";
  import { live } from "../lib/live.svelte";
  import { notices } from "../lib/notices.svelte";
  import { href } from "../lib/router.svelte";
  import Collection from "../lib/ui/Collection.svelte";
  import DownloadRows from "../lib/ui/DownloadRows.svelte";
  import DownloadTabs from "../lib/ui/DownloadTabs.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";

  type All = Schemas["DownloadsDto"];
  type Row = Schemas["DownloadDto"];

  let turn = $state(0);
  let clock = $state(Date.now());
  const key = $derived(`${String(turn)}:${String(downloading.list)}`);

  const load = async (): Promise<All> => must(await api.GET("/api/downloads"));

  // The elapsed time counts here, from what the server last said.
  $effect(() => {
    if (downloading.now === undefined) return;
    const timer = setInterval(() => { clock = Date.now(); }, 1000);
    return () => { clearInterval(timer); };
  });
  const since = (now: Schemas["DownloadNowDto"]): number => (now.elapsed_ms ?? 0) + Math.max(0, clock - downloading.at);

  /** The server says when the list changed; without the socket it is read after one's own edits. */
  const edited = (): void => { if (!live.connected) turn++; };

  const title = (d: Row): string => d.track?.title ?? "A song that is gone";

  async function takeOff(rows: readonly { recording: Schemas["RecordingUid"] }[]): Promise<void> {
    for (const d of rows) await forget(d.recording);
    edited();
  }
  async function cancelAll(rows: readonly Row[]): Promise<void> {
    await takeOff(rows);
    notices.say(`Cancelled ${count(rows.length, "download")}`, { label: "Undo", act: () => retry(rows) });
  }
  async function wipe(state: "done" | "failed"): Promise<void> {
    await clear(state);
    edited();
  }
  async function retry(rows: readonly Row[]): Promise<void> {
    await again(rows);
    edited();
  }

  /** What came is shown the library's way, or row by row with its files. */
  let files = $state(false);

  /** The page in one line: what goes on, what came today, how long it takes, what room there is. */
  function summary(all: All, waiting: number, failed: number, now: boolean): string {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- read once
    const today = new Date().setHours(0, 0, 0, 0);
    const came = all.items.filter((d) => d.state === "done" && (d.finished_at ?? 0) >= today).length;
    const wait = left(waiting + (now ? 1 : 0), all.each_ms, all.read_only || (all.pause ?? null) !== null);
    return [
      now ? "1 on its way" : "",
      waiting > 0 ? `${waiting.toLocaleString()} waiting` : "",
      failed > 0 ? `${failed.toLocaleString()} failed` : "",
      came > 0 ? `${came.toLocaleString()} came today` : "",
      wait === undefined ? "" : `${wait} left`,
      all.free_bytes === null || all.free_bytes === undefined ? "" : `${size(all.free_bytes)} free on the music disk`,
    ].filter((x) => x !== "").join(" · ");
  }
</script>

{#snippet waitingActs(rows: Row[])}
  {@const mine = rows.filter((d) => d.state === "waiting")}
  {#if mine.some((d) => (d.attempts ?? 0) > 0)}<button type="button" class="quiet" onclick={() => { notices.attempt(retry(mine)); }}>Try now</button>{/if}
  {#if mine.length > 0}<button type="button" class="quiet" onclick={() => { notices.attempt(takeOff(mine)); }}>Cancel</button>{/if}
{/snippet}
{#snippet failedActs(rows: Row[])}
  {#if rows.some((d) => d.track)}<button type="button" class="quiet" onclick={() => { notices.attempt(retry(rows)); }}>Try again</button>{/if}
  <button type="button" class="quiet" onclick={() => { notices.attempt(takeOff(rows)); }}>Remove</button>
{/snippet}

<PageHead title="Downloads" />
<DownloadTabs />
<Load waiting="Loading…" on={key} {load}>
  {#snippet children(all)}
    {@const done = all.items.filter((d) => d.state === "done")}
    {@const now = live.connected ? downloading.now : (all.now ?? undefined)}
    {@const queue = all.items.filter((d) => (d.state === "waiting" && d.recording !== now?.recording) || d.state === "filed")}
    {@const failed = all.items.filter((d) => d.state === "failed")}
    <div class="settings downloads">
      <p class="soft">{summary(all, queue.length, failed.length, now !== undefined)}</p>
      {#if all.read_only}
        <p role="status" class="warn">Waiting: the music folders are read-only (Server settings).</p>
      {/if}
      {#if all.pause}
        <p role="status" class="warn">{all.pause.says} They go on after {new Date(all.pause.until).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}.</p>
      {/if}
      {#if now !== undefined}
        {@const row = all.items.find((d) => d.recording === now.recording)}
        {@const pct = progress(now.bytes, now.total)}
        <section class="live" aria-label="Downloading now">
          <h2>Downloading now</h2>
          <div class="now row">
            <span class="what">
              <a href={href({ page: "song", id: now.recording })}><b>{row !== undefined ? title(row) : "A song"}</b></a>
              {#if row?.track !== null && row?.track !== undefined}<small>{row.track.artist} · {formatLabel(row.format)}</small>{/if}
            </span>
            <span class="status" role="status">
              {STEPS[now.step]}{#if now.step === "fetching" || now.bytes > 0} · {amount(now.bytes, now.total)}{#if pct !== undefined} ({pct}%){/if}{/if} · {elapsed(live.connected ? since(now) : (now.elapsed_ms ?? 0))}
            </span>
            <progress max="100" value={pct} aria-label="Download progress"></progress>
            <button type="button" class="quiet" onclick={() => { notices.attempt(takeOff([now])); }}>Cancel</button>
          </div>
        </section>
      {/if}
      {#if queue.length > 0}
        <section aria-label="Waiting">
          {@const waiting = queue.filter((d) => d.state === "waiting")}
          <div class="head">
            <h2>Waiting ({queue.length.toLocaleString()})</h2>
            {#if waiting.length > 1}<button type="button" class="quiet small" onclick={() => { notices.attempt(cancelAll(waiting)); }}>Cancel all</button>{/if}
          </div>
          <DownloadRows rows={queue} all={all.items} tries={all.most_tries ?? 0} acts={waitingActs} />
        </section>
      {/if}
      {#if failed.length > 0}
        <section aria-label="Failed downloads">
          <div class="head">
            <h2>Failed ({failed.length.toLocaleString()})</h2>
            {#if failed.length > 1 && failed.some((d) => d.track)}<button type="button" class="quiet small" onclick={() => { notices.attempt(retry(failed)); }}>Try all again</button>{/if}
            <button type="button" class="quiet small" onclick={() => { notices.attempt(wipe("failed")); }}>Clear</button>
          </div>
          <DownloadRows rows={failed} all={all.items} tries={all.most_tries ?? 0} acts={failedActs} />
        </section>
      {/if}
      {#if now === undefined && all.items.length === 0}
        <p class="soft empty">Nothing was downloaded yet. A streamed song, album or playlist has “Download to the server” in its menu: it becomes files in the library.</p>
      {/if}
    </div>
    {#if done.length > 0}
      <div class="head in">
        <h2>In the library <small>{count(done.length, "song")}</small></h2>
        <button type="button" class="quiet small" aria-pressed={files} onclick={() => { files = !files; }}>{files ? "Show as a library" : "Show their files"}</button>
        <button type="button" class="quiet small" title="Forget this list; the files stay" onclick={() => { notices.attempt(wipe("done")); }}>Clear the list</button>
      </div>
      {#if files}
        <div class="files"><DownloadRows rows={done} all={all.items} tries={all.most_tries ?? 0} /></div>
      {:else}
        <Collection tracks={done.toSorted((a, b) => (b.finished_at ?? 0) - (a.finished_at ?? 0)).flatMap((d) => d.track ?? [])} order="downloads" what="the downloads" />
      {/if}
    {/if}
  {/snippet}
</Load>

<style>
  .soft {
    color: var(--ink-soft);
  }
  .warn {
    flex-basis: 100%;
  }
  h2 {
    margin: 0;
    font-size: var(--size-heading);
    font-weight: 700;
  }
  section {
    display: grid;
    gap: 4px;
  }
  .head h2 {
    margin-inline-end: auto;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 12px;
    min-height: 50px;
    padding: 5px 0;
    border-bottom: 1px solid var(--line);
  }
  .in {
    padding: 8px 28px 14px;
  }
  .in h2 {
    flex: 1;
  }
  .files {
    padding: 0 28px 14px;
  }
  .live .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 8px 14px;
    align-items: center;
  }
  .live progress {
    grid-column: 1 / -1;
    height: 6px;
    accent-color: var(--accent);
  }
  .live .status {
    color: var(--ink-soft);
    font-size: var(--size-small);
    text-align: end;
  }
  .live button {
    grid-column: 2;
    grid-row: 1;
    align-self: start;
  }
  .live .what {
    grid-column: 1;
    grid-row: 1;
  }
  .status {
    font-variant-numeric: tabular-nums;
  }
  .what a:hover {
    text-decoration: underline;
  }
  @media (max-width: 720px) {
    .in,
    .files {
      padding-inline: 18px;
    }
    .live .row {
      grid-template-columns: minmax(0, 1fr);
    }
    .live .what,
    .live button,
    .live .status {
      grid-column: 1;
      grid-row: auto;
      text-align: start;
    }
  }
</style>
