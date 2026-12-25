<script lang="ts">
  // One app of another API that plays now: what, where, and its buttons if it takes any. An app that can't be
  // steered has none, rather than dead ones.
  import { apps, type AppPlaying } from "../apps.svelte";
  import { clock } from "../format";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { begun } from "../player/latest";
  import Beat from "./Beat.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import SongNames from "./SongNames.svelte";

  const { app }: { app: AppPlaying } = $props();
  const t = $derived(app.song ?? undefined);
  const length = $derived(t?.duration_ms ?? 0);
  let drag: number | undefined = $state();
  const at = $derived(drag ?? apps.position(app));
  $effect(() => apps.watch());
  const steer = (order: Parameters<typeof apps.steer>[1]): void => { notices.attempt(apps.steer(app, order)); };
  async function goOn(): Promise<void> {
    const still = begun();
    const q = await apps.take(app.device);
    if (still()) player.play(q.source, q.tracks, q.start, q.position_ms);
    apps.open = false;
  }
</script>

<section class="app" aria-label="{app.name} plays">
  <Cover url={t?.cover_url} name={t?.album ?? app.title} size={56} />
  <span class="names">
    {#if t !== undefined}<SongNames {t} from={t} />{:else}<b class="cut">{app.title}</b><small class="cut">{app.artist}</small>{/if}
  </span>
  <small class="told"><b><Beat on={app.playing} />{app.playing ? "Playing now" : "Paused"}</b><span class="cut">{app.name}</span></small>
  {#if at !== undefined && length > 0}
    <div class="where figures">
      <span>{clock(at)}</span>
      {#if app.steers}
        <input type="range" min="0" max={length} step="1000" value={at} style:--played="{(at / length) * 100}%" aria-label="Position on {app.name}" aria-valuetext="{clock(at)} of {clock(length)}"
          oninput={(e) => (drag = e.currentTarget.valueAsNumber)}
          onchange={(e) => { steer({ kind: "seek", position_ms: e.currentTarget.valueAsNumber }); drag = undefined; }} />
      {:else}
        <progress max={length} value={at}></progress>
      {/if}
      <span>{clock(length)}</span>
    </div>
  {/if}
  {#if app.steers}
    <div class="keys">
      <button type="button" class="round" aria-label="Previous on {app.name}" onclick={() => { steer({ kind: "previous" }); }}><Icon name="previous" fill size={22} /></button>
      <button type="button" class="round" aria-label="{app.playing ? "Pause" : "Play"} on {app.name}" onclick={() => { steer({ kind: app.playing ? "pause" : "play" }); }}><Icon name={app.playing ? "pause" : "play"} fill size={24} /></button>
      <button type="button" class="round" aria-label="Next on {app.name}" onclick={() => { steer({ kind: "next" }); }}><Icon name="next" fill size={22} /></button>
      {#if app.loud}
        <label class="volume"><Icon name="volume" />
          <input type="range" min="0" max="100" value={app.volume ?? 100} style:--played="{app.volume ?? 100}%" aria-label="Volume of {app.name}" onchange={(e) => { steer({ kind: "volume", percent: e.currentTarget.valueAsNumber }); }} />
        </label>
      {/if}
    </div>
  {/if}
  {#if app.offers === true || (app.steers && player.track !== undefined)}
    <div class="moves">
      {#if app.offers}<button type="button" class="quiet" onclick={() => { notices.attempt(goOn()); }}>Go on in chorus</button>{/if}
      {#if app.steers && player.track !== undefined}<button type="button" class="quiet" onclick={() => { notices.attempt(apps.hand(app.device)); }}>Play my chorus queue there</button>{/if}
    </div>
  {/if}
</section>

<style>
  .app {
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr) auto;
    gap: 10px 14px;
    align-items: center;
    padding: 12px 16px 12px 12px;
    border-radius: var(--radius-panel);
    background: var(--hover);
    --cover-radius: 8px;
  }
  .names {
    display: grid;
    min-width: 0;
  }
  small {
    color: var(--ink-soft);
  }
  .told {
    display: grid;
    justify-items: end;
    min-width: 0;
  }
  .told b {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    color: var(--accent);
  }
  .where,
  .keys,
  .moves {
    grid-column: 1 / -1;
  }
  .where {
    display: grid;
    grid-template-columns: 42px 1fr 42px;
    gap: 12px;
    align-items: center;
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  .where span:last-child {
    text-align: end;
  }
  progress {
    width: 100%;
    height: 4px;
    accent-color: var(--accent);
  }
  .keys {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }
  .moves {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
  }
  .volume {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 140px;
    margin-inline-start: 12px;
    color: var(--ink-soft);
  }
</style>
