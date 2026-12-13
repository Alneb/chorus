<script lang="ts">
  import { marks, type Target } from "../marks.svelte";
  import Icon from "./Icon.svelte";
  const { of, title }: { of: Target; title: string } = $props();
  const loved = $derived(marks.loved(of));
</script>

<button
  type="button"
  class="round"
  class:loved
  aria-pressed={loved}
  aria-label="Love {title}"
  onclick={(e) => {
    e.stopPropagation();
    marks.love(of, !loved);
  }}
>
  <Icon name="heart" fill={loved} size={18} />
</button>

<style>
  .loved {
    color: var(--accent);
  }
</style>
