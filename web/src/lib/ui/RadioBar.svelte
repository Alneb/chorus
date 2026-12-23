<script lang="ts">
  // Over the next songs while the queue is a radio: what it is around, and its controls behind one button.
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { CONTROLS, radio } from "../radio.svelte";
  import Icon from "./Icon.svelte";

  let open = $state(false);
  // The server's radio follows the queue: any change of its songs is another answer.
  const queue = $derived(`${player.track?.id ?? ""}:${player.following.map((e) => e.id).join(",")}`);
  $effect(() => {
    void queue;
    const soon = setTimeout(() => void radio.read(), 250);
    return () => { clearTimeout(soon); };
  });
</script>

{#if radio.now !== undefined && radio.controls !== undefined}
  {@const now = radio.controls}
  <section aria-label="Radio">
    <div class="line">
      <Icon name="mix" size={18} />
      <span class="cut"><b>Radio</b> · {radio.now.of.name}</span>
      <button type="button" class:open aria-expanded={open} aria-label="Radio controls" title="Radio controls" onclick={() => { open = !open; }}><Icon name="tune" size={18} /></button>
    </div>
    {#if open}
      <div class="controls">
        {#each CONTROLS as c (c.key)}
          <label>
            <span class="ends" aria-hidden="true"><span class:near={now[c.key] < 40}>{c.low}</span><span class:near={now[c.key] > 60}>{c.high}</span></span>
            <input
              type="range" min="0" max="100" step="5" value={now[c.key]} style:--played="{now[c.key]}%" aria-label={c.name}
              aria-valuetext={now[c.key] < 40 ? c.low : now[c.key] > 60 ? c.high : "In between"}
              oninput={(e) => { radio.turn(c.key, e.currentTarget.valueAsNumber); }}
            />
          </label>
        {/each}
        <p>
          <small>The next three songs stay. The ones after them follow you.</small>
          <button type="button" class="quiet small" onclick={() => { open = false; notices.attempt(radio.stop()); }}>Stop the radio</button>
        </p>
      </div>
    {/if}
  </section>
{/if}

<style>
  section {
    margin-block: -4px 12px;
    border-bottom: 1px solid var(--line);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 44px;
    color: var(--ink-soft);
  }
  .line span {
    flex: 1;
    min-width: 0;
  }
  b {
    color: var(--ink);
    font-weight: 700;
  }
  .line button {
    display: grid;
    flex: none;
    place-items: center;
    width: 36px;
    height: 36px;
    margin-inline-end: -8px;
    border-radius: var(--radius-control);
  }
  .line button:hover,
  .open {
    background: var(--hover);
    color: var(--ink);
  }
  .controls {
    display: grid;
    gap: 14px;
    padding-block: 6px 12px;
  }
  label {
    display: grid;
    gap: 2px;
  }
  .ends {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  .near {
    color: var(--ink);
    font-weight: 600;
  }
  input {
    width: 100%;
  }
  p {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 0;
    color: var(--ink-soft);
  }
  p button {
    flex: none;
  }
  @media (pointer: coarse) {
    .line button {
      width: 44px;
      height: 44px;
    }
    input {
      min-height: 32px;
    }
  }
</style>
