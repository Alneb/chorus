<script lang="ts">
  // The "download" sign with how far it is around it. `share`: 0 to 1; left out, nobody knows yet and it turns.
  const { size, share }: { size: number; share: number | undefined } = $props();
</script>

<svg viewBox="0 0 36 36" width={size} height={size} aria-hidden="true" class:unknown={share === undefined}>
  <circle cx="18" cy="18" r="15" /><circle class="far" cx="18" cy="18" r="15" pathLength="100" stroke-dasharray="{share === undefined ? 25 : Math.max(8, share * 100)} 100" />
  <path d="M18 11v12M13 18.5l5 5 5-5" />
</svg>

<style>
  svg {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2.6;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  circle:not(.far) {
    stroke: var(--hover);
  }
  .far {
    rotate: -90deg;
    transform-origin: center;
    transition: stroke-dasharray 0.4s;
  }
  @media (prefers-reduced-motion: no-preference) {
    .unknown .far {
      animation: turn 1.1s linear infinite;
    }
  }
  @keyframes turn {
    to {
      rotate: 270deg;
    }
  }
</style>
