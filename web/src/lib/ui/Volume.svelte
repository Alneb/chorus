<script lang="ts">
  import { player } from "../player";
  import Icon from "./Icon.svelte";
  import { LOUDER } from "./keys.svelte";
  import { mute } from "./mute.svelte";
  /** The wheel turns it too, a step at a time; the page stays where it is. */
  function wheel(el: HTMLElement): () => void {
    let turned = 0;
    const turn = (e: WheelEvent): void => {
      if (e.ctrlKey || e.deltaY === 0) return;
      e.preventDefault();
      // A touchpad says many small turns where a wheel says one.
      turned = Math.sign(turned) === Math.sign(e.deltaY) ? turned + e.deltaY : e.deltaY;
      if (e.deltaMode === WheelEvent.DOM_DELTA_PIXEL && Math.abs(turned) < 40) return;
      turned = 0;
      player.setVolume(Math.max(0, Math.min(100, player.volume - Math.sign(e.deltaY) * LOUDER)));
    };
    el.addEventListener("wheel", turn, { passive: false });
    return () => { el.removeEventListener("wheel", turn); };
  }
  const label = $derived(mute.on ? "Sound on" : "Mute");
</script>

<div class="volume" {@attach wheel}>
  <button type="button" aria-label={label} title={label} onclick={() => { mute.toggle(); }}><Icon name={mute.on ? "mute" : "volume"} /></button>
  <input
    type="range"
    min="0"
    max="100"
    value={player.volume}
    style:--played="{player.volume}%"
    aria-label="Volume"
    oninput={(e) => { player.setVolume(e.currentTarget.valueAsNumber); }}
  />
</div>

<style>
  .volume {
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100%;
    padding-inline-end: 8px;
    color: var(--ink-soft);
  }
  button {
    display: grid;
    flex: none;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
  }
  button:hover {
    color: var(--ink);
  }
</style>
