<script lang="ts">
  import type { Schemas } from "../api/client";
  import { marks } from "../marks.svelte";
  import Icon from "./Icon.svelte";
  const { recording, title }: { recording: Schemas["RecordingUid"]; title: string } = $props();
  const loved = $derived(marks.loved.has(recording));
</script>

<button
  type="button"
  class="round"
  class:loved
  aria-pressed={loved}
  aria-label="Love {title}"
  onclick={(e) => {
    e.stopPropagation();
    marks.toggle(recording);
  }}
>
  <Icon name="heart" fill={loved} size={18} />
</button>

<style>
  .loved {
    color: var(--accent);
  }
</style>
