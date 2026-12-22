<script lang="ts">
  // How this device sounds.
  import { notices } from "../../notices.svelte";
  import { player } from "../../player";
  import type { SoundMenu } from "../../player/sound";
  const ROWS = [["level", "Loudness"], ["crossfade", "Songs run into each other"], ["equaliser", "Equalizer"], ["speed", "Speed"]] as const;
  let menu: SoundMenu | undefined = $state.raw();
  notices.attempt(player.sound().then((m) => { menu = m; }));
  function choose(kind: keyof SoundMenu, which: number): void {
    notices.attempt(player.setSound(kind, which).then((m) => { menu = m; }));
  }
</script>

<fieldset>
  <legend>Sound</legend>
  {#if menu !== undefined}
    {#each ROWS as [kind, name] (kind)}
      <label class="choice">
        {name}
        <select class="field" value={menu[kind].now} disabled={menu[kind].names.length < 2} onchange={(e) => { choose(kind, Number(e.currentTarget.value)); }}>
          {#each menu[kind].names as says, i (says)}<option value={i}>{says}</option>{/each}
        </select>
      </label>
    {/each}
  {/if}
</fieldset>
