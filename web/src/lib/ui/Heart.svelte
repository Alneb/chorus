<script lang="ts">
  import { marks, type Target } from "../marks.svelte";
  import Icon from "./Icon.svelte";
  /** `also`: done when it is loved (an album's songs that aren't here yet are looked for). */
  const { of, title, also }: { of: Target; title: string; also?: (() => void) | undefined } = $props();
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
    if (!loved) also?.();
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
