<script lang="ts">
  // The top of a page about one thing: its picture, name, facts and buttons.
  import type { Snippet } from "svelte";
  import Latin from "./Latin.svelte";
  interface Props {
    title: string;
    picture?: Snippet | undefined;
    children?: Snippet;
    acts?: Snippet;
  }
  const { title, picture, children, acts }: Props = $props();
</script>

<header class:bare={picture === undefined}>
  {#if picture !== undefined}<div class="picture">{@render picture()}</div>{/if}
  <div class="text">
    <h1 class:long={title.length > 26}>{title}<Latin text={title} line /></h1>
    {@render children?.()}
    {#if acts !== undefined}<div class="acts">{@render acts()}</div>{/if}
  </div>
</header>

<style>
  header {
    display: grid;
    grid-template-columns: clamp(140px, 22%, 216px) 1fr;
    gap: 26px;
    align-items: end;
    padding: 28px 28px 20px;
  }
  .bare {
    grid-template-columns: 1fr;
    padding-bottom: 14px;
  }
  .text {
    display: grid;
    gap: 7px;
  }
  .long {
    font-size: clamp(28px, 3.2vw, 44px);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-top: 9px;
  }
  @media (max-width: 720px) {
    header {
      grid-template-columns: 1fr;
      padding: 20px 18px 14px;
    }
    .picture {
      --cover-radius: 22px;
    }
    h1,
    .long {
      font-size: 32px;
    }
  }
</style>
