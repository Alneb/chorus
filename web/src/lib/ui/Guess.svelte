<script lang="ts">
  // Beside a song that is only the best guess: says so, and opens what else it could be.
  interface Props {
    title: string;
    open: (e: MouseEvent) => void;
    /** Out of the Tab order, in a table that has keys of its own. */
    skipped?: boolean;
  }
  const { title, open, skipped = false }: Props = $props();
</script>

<button type="button" tabindex={skipped ? -1 : undefined} title="Chorus is not sure that this is the right song. Press to say which one it is." aria-label="{title} is only a guess: say which song it is" onclick={(e) => { e.stopPropagation(); open(e); }}>Guess</button>

<style>
  button {
    margin-inline-start: 6px;
    padding: 0 6px;
    border: 1px solid var(--line);
    border-radius: 999px;
    font-size: 11px;
    line-height: 1.4;
  }
</style>
