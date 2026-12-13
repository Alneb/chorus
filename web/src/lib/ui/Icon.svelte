<script lang="ts">
  import { ICONS, type IconName } from "./icons";
  const { name, fill = false, size = 20 }: { name: IconName; fill?: boolean; size?: number } = $props();
</script>

<svg viewBox="0 0 24 24" width={size} height={size} class:fill aria-hidden="true"><path d={ICONS[name]} /></svg>

<style>
  svg {
    display: block;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.9;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .fill {
    fill: currentColor;
    stroke-width: 1;
  }
</style>
