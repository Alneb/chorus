<script lang="ts">
  // How this device sounds.
  import { notices } from "../../notices.svelte";
  import { player } from "../../player";
  import type { SoundMenu } from "../../player/sound";
  type Kind = keyof SoundMenu;
  const USUAL: readonly [Kind, string][] = [["level", "Loudness"], ["crossfade", "Fade between songs"]];
  const RARE: readonly [Kind, string][] = [["equaliser", "Equalizer"], ["speed", "Speed"]];
  let menu: SoundMenu | undefined = $state.raw();
  notices.attempt(player.sound().then((m) => { menu = m; }));
  function choose(kind: Kind, which: number): void {
    notices.attempt(player.setSound(kind, which).then((m) => { menu = m; }));
  }
</script>

{#snippet row(m: SoundMenu, kind: Kind, name: string)}
  <label class="choice">
    {name}
    <select class="field" value={m[kind].now} disabled={m[kind].names.length < 2} onchange={(e) => { choose(kind, Number(e.currentTarget.value)); }}>
      {#each m[kind].names as says, i (says)}<option value={i}>{says}</option>{/each}
    </select>
  </label>
{/snippet}

<fieldset>
  <legend>Sound on this device</legend>
  {#if menu !== undefined}
    {@const m = menu}
    {#each USUAL as [kind, name] (kind)}{@render row(m, kind, name)}{/each}
    <details>
      <summary>Equalizer and speed <small>{RARE.map(([kind]) => m[kind].names[m[kind].now] ?? "").filter((x) => x !== "").join(" · ")}</small></summary>
      {#each RARE as [kind, name] (kind)}{@render row(m, kind, name)}{/each}
    </details>
  {/if}
</fieldset>
