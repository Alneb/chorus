<script lang="ts">
  import { player } from "../player";
  import Icon from "./Icon.svelte";
  import { mute } from "./mute.svelte";
  const label = $derived(mute.on ? "Sound on" : "Mute");
</script>

<div class="volume">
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
