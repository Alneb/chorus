<script lang="ts">
  import { player } from "../player";
  import Icon from "./Icon.svelte";
</script>

<label class="volume">
  <Icon name="volume" />
  <input
    type="range"
    min="0"
    max="100"
    value={player.volume}
    style:--played="{player.volume}%"
    aria-label="Volume"
    oninput={(e) => { player.setVolume(e.currentTarget.valueAsNumber); }}
  />
</label>

<style>
  .volume {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding-inline-end: 8px;
    color: var(--ink-soft);
  }
</style>
