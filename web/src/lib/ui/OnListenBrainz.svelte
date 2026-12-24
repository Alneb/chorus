<script lang="ts">
  // One's playlist at ListenBrainz: putting it there, who sees it, and taking it off again.
  import type { Schemas } from "../api/client";
  import { count } from "../format";
  import { notices } from "../notices.svelte";
  import { putOnListenBrainz, takeOffListenBrainz } from "../playlists";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  interface Props { id: Schemas["PlaylistUid"]; name: string; there: Schemas["OnListenBrainz"] | null | undefined; close: () => void }
  const { id, name, there, close }: Props = $props();
  const on = $derived(there !== null && there !== undefined && !there.gone ? there : undefined);
  /** Who sees it, before it is there. */
  let open = $state(false);
  let busy = $state(false);

  async function put(shown: boolean): Promise<void> {
    busy = true;
    try {
      const now = await putOnListenBrainz(id, shown);
      if (on === undefined) notices.say(`“${name}” is on ListenBrainz${now.left_out === 0 ? "" : `, without ${count(now.left_out, "song")}`}.`);
    } finally {
      busy = false;
    }
  }

  async function takeOff(copyToo: boolean): Promise<void> {
    await takeOffListenBrainz(id, copyToo);
    notices.say(copyToo ? `“${name}” is deleted from ListenBrainz.` : `The copy of “${name}” on ListenBrainz stays as it is now.`);
    close();
  }

  function askOff(e: MouseEvent): void {
    menu.open(e, [
      { label: "Leave the copy there", icon: "link", act: () => { notices.attempt(takeOff(false)); } },
      { label: "Delete the copy there too", icon: "trash", act: () => { notices.attempt(takeOff(true)); } },
    ], "Take it off ListenBrainz");
  }
</script>

<section class="list-panel">
  <h2>On ListenBrainz <button type="button" class="round" aria-label="Close ListenBrainz" onclick={close}><Icon name="close" size={16} /></button></h2>
  {#if on === undefined}
    <p>{there?.gone === true ? "It was deleted at ListenBrainz." : "Your ListenBrainz account gets a copy, which is kept as this playlist is."} Songs without a MusicBrainz id can’t go there.</p>
    <label><input type="checkbox" bind:checked={open} />Anyone may see it there</label>
    <div class="acts"><button type="button" class="go" disabled={busy} onclick={() => { notices.attempt(put(open)); }}>{there?.gone === true ? "Put it there again" : "Put it there"}</button></div>
  {:else}
    <p>
      <a href={on.address} target="_blank" rel="noopener">{count(on.songs, "song")} there</a>{#if on.left_out > 0}. {count(on.left_out, "song")} left out: chorus has no MusicBrainz id for {on.left_out === 1 ? "it" : "them"}{/if}.
    </p>
    {#if on.failure !== null && on.failure !== undefined}<p>The last change isn’t there yet. {on.failure}</p>{/if}
    <label><input type="checkbox" checked={on.public} disabled={busy} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, put(e.currentTarget.checked)); }} />Anyone may see it there</label>
    <div class="acts"><button type="button" class="quiet" onclick={askOff}>Take it off…</button></div>
  {/if}
</section>

<style>
  section {
    display: grid;
    gap: 12px;
  }
  h2,
  label {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  h2 {
    justify-content: space-between;
  }
  p {
    color: var(--ink-soft);
  }
</style>
