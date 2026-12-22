<script lang="ts">
  // One to five stars; the star already given takes the rating away.
  import { marks, STARS, type Target } from "../marks.svelte";
  import Icon from "./Icon.svelte";
  const { of, title }: { of: Target; title: string } = $props();
  const given = $derived(marks.stars(of) ?? 0);
</script>

<span role="group" aria-label="Rating of {title}">
  {#each STARS as n (n)}
    <button type="button" class:on={n <= given} aria-pressed={n === given} aria-label="{n} of 5" onclick={() => { marks.rate(of, n === given ? undefined : n); }}>
      <Icon name="discover" fill={n <= given} size={19} />
    </button>
  {/each}
</span>

<style>
  span {
    display: inline-flex;
    margin-inline-start: -4px;
  }
  button {
    padding: 4px;
    color: var(--ink-soft);
  }
  @media (pointer: coarse) {
    span {
      margin-inline-start: -12px;
    }
    button {
      padding: 12px;
    }
  }
  .on,
  button:hover {
    color: var(--accent);
  }
</style>
