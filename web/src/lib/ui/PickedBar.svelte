<script lang="ts">
  // What can be done with the rows picked, at the thumb's reach: the actions used most as buttons, the
  // rest in their menu. It comes with the first pick on a touch screen, and with the second one by mouse.
  import { actionsFor, specOf, type Action, type Subject } from "../actions/model";
  import { marks } from "../marks.svelte";
  import { can, openMenu, runHere } from "./actions";
  import Icon from "./Icon.svelte";
  interface Props {
    subject: Extract<Subject, { kind: "songs" }>;
    all: () => void;
    close: () => void;
  }
  const { subject, all, close }: Props = $props();
  const n = $derived(subject.tracks.length);
  const FIRST: readonly Action[] = ["enqueue", "addToPlaylist", "love", "copySongs", "removeFromPlaylist", "removeFromQueue"];
  const offered = $derived(actionsFor(subject, can(subject)));
  const buttons = $derived(FIRST.filter((a) => offered.includes(a)));
  const loved = $derived(n > 0 && subject.tracks.every((t) => marks.loved({ kind: "recording", id: t.recording })));
  /** Songs taken out are no longer there to be picked. */
  function act(a: Action, e: MouseEvent): void {
    runHere(a, subject, e);
    if (a === "removeFromPlaylist" || a === "removeFromQueue") close();
  }
</script>

<div class="picked-bar" role="toolbar" aria-label="Songs picked">
  <button type="button" class="round" aria-label="Stop picking" onclick={close}><Icon name="close" /></button>
  <button type="button" class="n" title="Pick all" aria-label="{n} picked. Pick all" onclick={all}><b>{n}</b><span>picked</span></button>
  {#each buttons as a (a)}
    <button type="button" class="round" class:on={a === "love" && loved} disabled={n === 0} aria-label={specOf(a).label} title={specOf(a).label} onclick={(e) => { act(a, e); }}>
      <Icon name={specOf(a).icon ?? "more"} fill={a === "love" && loved} />
    </button>
  {/each}
  <button type="button" class="round" disabled={n === 0} aria-haspopup="menu" aria-label="More" onclick={(e) => { openMenu(e, subject); }}><Icon name="more" /></button>
</div>

<style>
  .picked-bar {
    position: sticky;
    z-index: 4;
    bottom: 10px;
    display: flex;
    align-items: center;
    width: fit-content;
    max-width: 100%;
    margin: 10px auto;
    padding: 4px 6px;
    border: 1px solid var(--line);
    border-radius: 26px;
    background: color-mix(in oklab, var(--ink) 9%, var(--panel));
    box-shadow: 0 8px 26px rgb(0 0 0 / 0.35);
  }
  .n {
    flex: none;
    min-height: 40px;
    padding: 0 8px 0 2px;
    white-space: nowrap;
  }
  .round {
    flex: 0 1 40px;
    min-width: 34px;
    color: var(--ink);
  }
  .n span {
    margin-inline-start: 0.3em;
  }
  /* Beside the next songs there is room for the number alone. */
  @container (max-width: 330px) {
    .n span {
      display: none;
    }
    .n {
      padding-inline: 2px;
    }
    .round {
      min-width: 28px;
    }
  }
  .on {
    color: var(--accent);
  }
  button:disabled {
    opacity: 0.4;
  }
</style>
