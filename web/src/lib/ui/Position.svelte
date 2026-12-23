<script lang="ts">
  // Where the song is: its waveform [G-344], or a plain bar until the server has measured one and
  // for streams, which have none.
  import { waveform } from "../data";
  import { clock } from "../format";
  import { player } from "../player";
  /** `edge`: a thin line along the player's edge, whose times stand elsewhere (`drag` is theirs to read).
   *  While dragging, the thumb follows the hand and the song plays on. */
  let { tall = false, edge = false, drag = $bindable() }: { tall?: boolean; edge?: boolean; drag?: number | undefined } = $props();
  /** The song that was playing when the thumb was taken: another one that began since is not moved by that hand. */
  let taken: string | undefined;
  function hold(to: number): void {
    taken ??= id;
    if (taken === id) drag = to;
  }
  function drop(to?: number): void {
    if (to !== undefined && (taken ?? id) === id) player.seek(to);
    taken = drag = undefined;
  }
  const at = $derived(drag ?? player.position);
  const share = $derived(player.duration === 0 ? 0 : Math.min(100, (at / player.duration) * 100));
  /** Few enough bars that each one can be seen on a phone; the server sends two hundred levels. */
  const BARS = 100;
  let levels: readonly number[] = $state.raw([]);
  const id = $derived(player.track?.id);
  $effect(() => {
    const of = id;
    levels = [];
    drag = undefined;
    if (of === undefined || edge) return;
    waveform(of).then(
      (w) => {
        if (of === id) levels = w;
      },
      () => undefined, // the plain bar stays
    );
  });
  const bars = $derived.by(() => {
    if (levels.length === 0) return "";
    const per = levels.length / BARS;
    return Array.from({ length: BARS }, (_, i) => {
      const level = Math.max(...levels.slice(Math.floor(i * per), Math.ceil((i + 1) * per)));
      const half = Math.max(1.5, (level / 100) * 48);
      return `M${String(i + 0.5)} ${(50 - half).toFixed(1)}V${(50 + half).toFixed(1)}`;
    }).join("");
  });
</script>

<div class="position figures" class:tall class:edge>
  {#if !edge}<span class="now">{clock(at)}</span>{/if}
  <div class="track">
  {#if bars !== ""}
    <svg viewBox="0 0 {BARS} 100" preserveAspectRatio="none" aria-hidden="true">
      <path d={bars} />
      <path class="played" d={bars} style:clip-path="inset(0 {100 - share}% 0 0)" />
    </svg>
  {/if}
  <input
    type="range"
    class:drawn={bars !== ""}
    min="0"
    max={player.duration}
    step="1000"
    value={at}
    style:--played="{share}%"
    disabled={player.track === undefined}
    aria-label="Position"
    aria-valuetext="{clock(at)} of {clock(player.duration)}"
    oninput={(e) => { hold(e.currentTarget.valueAsNumber); }}
    onchange={(e) => { drop(e.currentTarget.valueAsNumber); }}
    onpointerup={() => { setTimeout(drop); /* let go where it was taken: no change is told */ }}
  />
  </div>
  {#if !edge}<span>{clock(player.duration)}</span>{/if}
</div>

<style>
  .position {
    display: grid;
    grid-template-columns: 42px 1fr 42px;
    gap: 12px;
    align-items: center;
    width: 100%;
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  .now {
    color: var(--ink);
    text-align: end;
  }
  .track {
    position: relative;
    height: var(--waveform-height);
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  path {
    fill: none;
    stroke: var(--waveform-rest);
    stroke-width: 0.56;
  }
  .played {
    clip-path: inset(0 100% 0 0);
    stroke: var(--accent);
  }
  input {
    position: absolute;
    inset: 0;
    height: 100%;
  }
  /* The waveform is the bar; the thumb shows only to a keyboard. */
  .drawn {
    background: none;
  }
  .drawn:not(:focus-visible)::-webkit-slider-thumb {
    opacity: 0;
  }
  .drawn:not(:focus-visible)::-moz-range-thumb {
    opacity: 0;
  }
  /* Four pixels to see, sixteen to hit. */
  .edge {
    display: block;
    height: 4px;
  }
  .edge .track {
    top: -6px;
    height: 16px;
  }
  .edge input:not(:hover, :focus-visible)::-webkit-slider-thumb {
    opacity: 0;
  }
  .edge input:not(:hover, :focus-visible)::-moz-range-thumb {
    opacity: 0;
  }
  .tall {
    grid-template-columns: 1fr 1fr;
    gap: 4px;
  }
  .tall .track {
    grid-area: 1 / 1 / 2 / 3;
  }
  .tall .now {
    text-align: start;
  }
  .tall span:last-child {
    text-align: end;
  }
</style>
