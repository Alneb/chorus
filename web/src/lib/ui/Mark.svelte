<script lang="ts">
  // The logo, a choir and its soloist, in the theme's colours (docs/design/ICON.md). Beside its name, so it says nothing itself.
  const { size }: { size: number } = $props();
  const MOUTHS: readonly (readonly [number, number])[] = [[76, 330], [166, 266], [256, 266], [346, 286], [436, 350]];
</script>

<svg viewBox="32 78 448 360" height={size} width={(size * 448) / 360} aria-hidden="true">
  <path class="outer" d="M37 321a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0ZM397 341a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0Z" />
  <path class="inner" d="M127 257a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0ZM217 257a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0ZM307 277a39 39 0 0 1 78 0V395a39 39 0 0 1 -78 0Z" />
  <!-- Smaller than this the mouths only blur. -->
  {#if size >= 40}{#each MOUTHS as [x, y] (x)}<ellipse class="hole" cx={x} cy={y} rx="15" ry="21" />{/each}{/if}
  <path class="bird" d="M294 112L344 90L308 138ZM308 142L336 160L304 166ZM222 150L158 170L242 192Z" />
  <circle class="bird" cx="256" cy="146" r="49" />
  <path class="bird" d="M239 195V219M269 195V219" />
  <circle class="hole" cx="276" cy="126" r="8" />
</svg>

<style>
  svg {
    flex: none;
  }
  .outer {
    fill: color-mix(in oklab, var(--accent) 68%, var(--panel));
  }
  .inner {
    fill: var(--accent);
  }
  .bird {
    fill: var(--ink);
    stroke: var(--ink);
    stroke-width: 10;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .hole {
    fill: var(--panel);
  }
</style>
