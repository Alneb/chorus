<script lang="ts">
  // The three moving bars of the song that plays: in a song list's number column, on History's
  // "Playing now". They stand still while it is paused.
  import { player } from "../player";
  /** `on`: of a song that plays in another app, whether it does. */
  const { on }: { on?: boolean } = $props();
</script>

<span class="beat" class:still={!(on ?? player.playing)} aria-hidden="true"><i></i><i></i><i></i></span>

<style>
  .beat {
    display: flex;
    gap: 2px;
    align-items: end;
    height: 14px;
    color: var(--accent);
  }
  i {
    width: 3px;
    height: 100%;
    background: currentColor;
    transform-origin: bottom;
    animation: beat 0.9s ease-in-out infinite alternate;
  }
  i:nth-child(1) {
    animation-delay: -0.5s;
  }
  i:nth-child(3) {
    animation-delay: -0.25s;
  }
  .still i {
    animation-play-state: paused;
  }
  @keyframes beat {
    from {
      transform: scaleY(0.3);
    }
  }
</style>
