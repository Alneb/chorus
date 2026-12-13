<script lang="ts">
  // One to five stars; the star already given takes the rating away.
  import type { Schemas } from "../api/client";
  import { marks, STARS } from "../marks.svelte";
  import Icon from "./Icon.svelte";
  const { recording, title }: { recording: Schemas["RecordingUid"]; title: string } = $props();
  const given = $derived(marks.ratings.get(recording) ?? 0);
</script>

<span role="group" aria-label="Rating of {title}">
  {#each STARS as n (n)}
    <button type="button" class:on={n <= given} aria-pressed={n === given} aria-label="{n} of 5" onclick={() => { marks.rate(recording, n === given ? undefined : n); }}>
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
  .on,
  button:hover {
    color: var(--accent);
  }
</style>
