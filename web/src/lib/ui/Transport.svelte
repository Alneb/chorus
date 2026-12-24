<script lang="ts">
  import { player } from "../player";
  import { shuffleMenu } from "./actions";
  import Icon from "./Icon.svelte";
  const { big = false }: { big?: boolean } = $props();
  const REPEATS = { off: "Repeat: off", all: "Repeat: all", one: "Repeat: this song" };
  const none = $derived(player.track === undefined);
</script>

<div class="transport" class:big>
  <button type="button" class="round dot" aria-pressed={player.shuffled} aria-label="Shuffle" title="Shuffle (right click: how)" onclick={player.toggleShuffle} oncontextmenu={shuffleMenu}>
    <Icon name="shuffle" />
  </button>
  <button type="button" class="round step" aria-label="Previous" disabled={none} onclick={player.previous}>
    <Icon name="previous" fill size={24} />
  </button>
  <button type="button" class="pp" class:waiting={player.waiting || player.turning === true} aria-label={player.playing ? "Pause" : "Play"} disabled={none} onclick={player.toggle}>
    <Icon name={player.playing ? "pause" : "play"} fill size={big ? 34 : 24} />
  </button>
  <button type="button" class="round step" aria-label="Next" disabled={none} onclick={player.next}>
    <Icon name="next" fill size={24} />
  </button>
  <button
    type="button"
    class="round dot"
    aria-pressed={player.repeat !== "off"}
    aria-label={REPEATS[player.repeat]}
    title={REPEATS[player.repeat]}
    onclick={player.cycleRepeat}
  >
    <Icon name="repeat" />
    {#if player.repeat === "one"}<span class="one" aria-hidden="true">1</span>{/if}
  </button>
</div>

<style>
  .transport {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }
  .pp {
    display: grid;
    flex: none;
    place-items: center;
    width: 48px;
    height: 48px;
    margin: 0 6px;
    border-radius: 50%;
    background: var(--fill);
    color: var(--on-fill);
  }
  .pp:hover:not(:disabled) {
    filter: brightness(1.07);
  }
  .step {
    color: var(--ink);
  }
  .dot {
    position: relative;
  }
  .dot[aria-pressed="true"] {
    color: var(--accent);
  }
  /* On is never told by colour alone. */
  .dot[aria-pressed="true"]::after {
    content: "";
    position: absolute;
    bottom: 2px;
    width: 4px;
    height: 4px;
    border-radius: 50%;
    background: currentColor;
  }
  .one {
    position: absolute;
    top: 3px;
    right: 5px;
    font-size: 10.5px;
    font-weight: 800;
  }
  .waiting {
    animation: wait 1s ease-in-out infinite alternate;
  }
  @keyframes wait {
    to {
      opacity: 0.55;
    }
  }
  .big {
    justify-content: space-between;
  }
  .big .round {
    width: 52px;
    height: 52px;
  }
  .big .pp {
    width: 74px;
    height: 74px;
  }
</style>
