<script lang="ts" module>
  /** The window, opened by itself once after an update, and from Settings at any time. */
  class Open {
    now = $state(false);
  }
  export const news = new Open();
</script>

<script lang="ts">
  // What is new, once after an update; for who sees chorus for the first time, what it is (Shell draws it).
  import { Dialog } from "bits-ui";
  import { onMount } from "svelte";
  import { inApp } from "../app";
  import { LATEST, newsFor, type News } from "../news";
  import { ICONS, type IconName } from "./icons";
  import Icon from "./Icon.svelte";
  const { adds }: { adds: boolean } = $props();
  const SEEN = "chorus.news";
  const on = inApp ? "computer" : "browser";
  let shown: News | undefined = $state.raw();
  onMount(() => {
    shown = newsFor(localStorage.getItem(SEEN), adds, on);
    if (shown !== undefined) news.now = true;
    else localStorage.setItem(SEEN, LATEST);
  });
  const said = $derived(shown ?? newsFor(null, adds, on));
  const isIcon = (name: string): name is IconName => name in ICONS;
  const drawn = (name: string): IconName => (isIcon(name) ? name : "mix");
  function close(open: boolean): void {
    if (!open) localStorage.setItem(SEEN, LATEST);
  }
</script>

{#if said !== undefined}
  <Dialog.Root bind:open={news.now} onOpenChange={close}>
    <Dialog.Portal>
      <Dialog.Overlay class="palette-behind" />
      <Dialog.Content class="ask-dialog news-dialog">
        <div class="in">
          <Dialog.Title level={2} class="ask-title">{said.title}</Dialog.Title>
          <Dialog.Description class="soft">{said.lead}</Dialog.Description>
          <ul>
            {#each said.items as i (i.title)}
              <li><Icon name={drawn(i.icon)} size={22} /><div><b>{i.title}</b><p class="soft">{i.text}</p></div></li>
            {/each}
          </ul>
          <Dialog.Close class="go">Start listening</Dialog.Close>
        </div>
      </Dialog.Content>
    </Dialog.Portal>
  </Dialog.Root>
{/if}

<style>
  /* Longer than the other questions: in the middle, and only the list scrolls, so that the button stays in sight. */
  :global(.ask-dialog.news-dialog) {
    top: 50%;
    translate: -50% -50%;
  }
  :global(.news-dialog .go) {
    justify-content: center;
  }
  .in {
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-height: 88dvh;
    padding: 24px;
  }
  ul {
    display: grid;
    min-height: 0;
    overflow-y: auto;
    gap: 14px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: 22px 1fr;
    gap: 14px;
  }
  p {
    margin: 2px 0 0;
  }
</style>
