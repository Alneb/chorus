<script lang="ts">
  // The two first buttons of a page's head: play it, or shuffle it.
  import { notices } from "../notices.svelte";
  import Icon from "./Icon.svelte";
  const { play, disabled = false }: { play: (shuffled: boolean) => Promise<void>; disabled?: boolean } = $props();
</script>

<button type="button" class="go" {disabled} onclick={() => { notices.attempt(play(false)); }}><Icon name="play" fill />Play</button>
<button type="button" class="quiet" {disabled} onclick={() => { notices.attempt(play(true)); }}><Icon name="shuffle" />Shuffle</button>
