<script lang="ts">
  // The Downloads page (owner, 2026-12-14): the queue with the song being fetched now, failures
  // with their reason and retry, and the history. The server pushes the song being fetched and says
  // when the list changed (lib/downloading); nothing is asked for on a timer.
  import { api, type Schemas } from "../lib/api/client";
  import { must } from "../lib/data";
  import { again, clear, formatLabel, formatOf, forget, STATES, STEPS } from "../lib/downloads";
  import { amount, elapsed, progress } from "../lib/downloadProgress";
  import { downloading } from "../lib/downloading.svelte";
  import { ago, count } from "../lib/format";
  import { live } from "../lib/live.svelte";
  import { notices } from "../lib/notices.svelte";
  import { href } from "../lib/router.svelte";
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

  async function takeOff(id: Schemas["RecordingUid"]): Promise<void> {
    await forget(id);
    edited();
  }
  async function wipe(state: "done" | "failed"): Promise<void> {
    await clear(state);
    edited();
  }
  async function retry(d: Row): Promise<void> {
    await again([d]);
    edited();
  }
</script>

<PageHead title="Downloads">
  <p class="soft">Streamed songs on their way into the library as files. The folder and name pattern are set in Server settings.</p>
</PageHead>
<div class="settings downloads">
  <Load on={key} {load}>
    {#snippet children(all)}
      {@const now = live.connected ? downloading.now : (all.now ?? undefined)}
      {@const queue = all.items.filter((d) => (d.state === "waiting" && d.recording !== now?.recording) || d.state === "filed")}
      {@const failed = all.items.filter((d) => d.state === "failed")}
      {@const done = all.items.filter((d) => d.state === "done")}
      <p class="soft">New downloads use the server's format: <b>{formatOf(all.format).name}</b>. {formatOf(all.format).cost}</p>
      {#if all.read_only}
        <p role="status" class="warn">The music folders are read-only, so downloads wait until an administrator changes that under Server.</p>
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
            <button type="button" class="quiet" onclick={() => { notices.attempt(takeOff(now.recording)); }}>Cancel</button>
          </div>
        </section>
      {/if}
      {#if queue.length > 0}
        <section aria-label="Waiting">
          <div class="head"><h2>Waiting ({queue.length.toLocaleString()})</h2></div>
          <ul>
            {#each queue as d (d.recording)}
              <li>
                <span class="what">
                  <a href={href({ page: "song", id: d.recording })}><b>{title(d)}</b></a>
                  <small>{[d.track?.artist ?? "", STATES[d.state], formatLabel(d.format), (d.attempts ?? 0) > 0 ? `${count(d.attempts ?? 0, "try", "tries")} so far` : "", d.state === "waiting" && d.next_at !== null && d.next_at !== undefined ? `next try ${new Date(d.next_at).toLocaleTimeString()}` : "", d.reason ?? ""].filter((x) => x !== "").join(" · ")}</small>
                  {#if d.path !== null && d.path !== undefined}<small class="cut faint">{d.path}</small>{/if}
                </span>
                {#if d.state === "waiting"}
                  {#if (d.attempts ?? 0) > 0}<button type="button" class="quiet" onclick={() => { notices.attempt(retry(d)); }}>Try now</button>{/if}
                  <button type="button" class="quiet" onclick={() => { notices.attempt(takeOff(d.recording)); }}>Cancel</button>
                {/if}
              </li>
            {/each}
          </ul>
        </section>
      {/if}
      {#if failed.length > 0}
        <section aria-label="Failed downloads">
          <div class="head">
            <h2>Failed ({failed.length.toLocaleString()})</h2>
            <button type="button" class="quiet small" onclick={() => { notices.attempt(wipe("failed")); }}>Clear failures</button>
          </div>
          <ul>
            {#each failed as d (d.recording)}
              <li>
                <span class="what">
                  <a href={href({ page: "song", id: d.recording })}><b>{title(d)}</b></a>
                  <small>{[d.track?.artist ?? "", formatLabel(d.format), d.finished_at !== null && d.finished_at !== undefined ? ago(d.finished_at) : "", count(d.attempts ?? 0, "try", "tries")].filter((x) => x !== "").join(" · ")}</small>
                  {#if d.reason !== null && d.reason !== undefined}<small class="reason">{d.reason}</small>{/if}
                </span>
                {#if d.track !== null && d.track !== undefined}<button type="button" class="quiet" onclick={() => { notices.attempt(retry(d)); }}>Try again</button>{/if}
                <button type="button" class="quiet" onclick={() => { notices.attempt(takeOff(d.recording)); }}>Remove</button>
              </li>
            {/each}
          </ul>
        </section>
      {/if}
      {#if done.length > 0}
        <section aria-label="Download history">
          <div class="head">
            <h2>In the library ({done.length.toLocaleString()})</h2>
            <button type="button" class="quiet small" onclick={() => { notices.attempt(wipe("done")); }}>Clear history</button>
          </div>
          <ul>
            {#each done as d (d.recording)}
              <li>
                <span class="what">
                  <a href={href({ page: "song", id: d.recording })}><b>{title(d)}</b></a>
                  <small>{[d.track?.artist ?? "", formatLabel(d.format), d.finished_at !== null && d.finished_at !== undefined ? ago(d.finished_at) : "", d.path ?? ""].filter((x) => x !== "").join(" · ")}</small>
                </span>
                <button type="button" class="quiet" onclick={() => { notices.attempt(takeOff(d.recording)); }}>Remove from list</button>
              </li>
            {/each}
          </ul>
        </section>
      {/if}
      {#if now === undefined && all.items.length === 0}
        <p class="soft empty">Nothing is downloading. Use “Download” on a playlist, “Download the rest” on an album, or a song’s menu.</p>
      {/if}
    {/snippet}
  </Load>
</div>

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
  .reason {
    color: var(--accent);
  }
  .faint {
    opacity: 0.85;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  @media (max-width: 720px) {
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
