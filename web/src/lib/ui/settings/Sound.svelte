<script lang="ts">
  // How this device sounds: in the browser only the loudness, in the apps also what their own engine can do.
  import { inApp } from "../../app";
  import { notices } from "../../notices.svelte";
  import { player } from "../../player";
  import { changeSound, readSound, type SoundMenu } from "../../player/sound";
  const ROWS = [["level", "Loudness"], ["crossfade", "Songs run into each other"], ["equaliser", "Equalizer"]] as const;
  let menu: SoundMenu | undefined = $state.raw();
  if (inApp) notices.attempt(readSound().then((m) => { menu = m; }));
  function choose(kind: keyof SoundMenu, which: number): void {
    notices.attempt(changeSound(kind, which).then((m) => { menu = m; }));
  }
</script>

<fieldset>
  <legend>Sound</legend>
  {#if !inApp}
    <label class="choice"><input type="checkbox" checked={player.levelling} onchange={(e) => { player.setLevelling(e.currentTarget.checked); }} />Play every song about as loud</label>
  {:else if menu !== undefined}
    {#each ROWS as [kind, name] (kind)}
      <label class="choice">
        {name}
        <select class="field" value={menu[kind].now} onchange={(e) => { choose(kind, Number(e.currentTarget.value)); }}>
          {#each menu[kind].names as says, i (says)}<option value={i}>{says}</option>{/each}
        </select>
      </label>
    {/each}
  {/if}
</fieldset>
