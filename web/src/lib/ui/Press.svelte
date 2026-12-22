<script lang="ts">
  // Music was sent to this browser, which plays nothing before somebody has pressed something on the
  // page: said where it can't be missed, and one press does it (owner, 2026-12-22).
  import { player } from "../player";
</script>

{#if player.wantsPress}
  <div class="press" role="alertdialog" aria-labelledby="press-what" aria-describedby="press-why" tabindex="-1">
    <h2 id="press-what">{player.track === undefined ? "Music was sent here" : `Play “${player.track.title}” here?`}</h2>
    <p id="press-why">The browser makes no sound before you press something on this page.</p>
    <div class="acts">
      <button type="button" class="quiet" onclick={() => { player.pressed(false); }}>Not now</button>
      <button type="button" class="go" onclick={() => { player.pressed(true); }}>Play here</button>
    </div>
  </div>
{/if}

<style>
  .press {
    position: fixed;
    z-index: 32;
    top: 24vh;
    left: 50%;
    display: grid;
    gap: 14px;
    width: min(420px, calc(100vw - 24px));
    padding: 24px;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: var(--panel);
    translate: -50% 0;
  }
  p {
    color: var(--ink-soft);
  }
  .acts {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
  }
  .acts button {
    padding-inline: 20px;
  }
</style>
