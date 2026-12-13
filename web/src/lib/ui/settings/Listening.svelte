<script lang="ts">
  // What the server keeps for this user on every device: how to shuffle, how songs are sent.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must } from "../../data";
  import { notices } from "../../notices.svelte";
  import { player } from "../../player";
  import { SHUFFLERS } from "../actions";
  import Load from "../Load.svelte";
  type Settings = Schemas["UserSettingsDto"];
  type Quality = Schemas["StreamQuality"]["wifi"];
  const QUALITIES: [Quality, string][] = [
    ["original", "As the file is"], ["high", "High, 192 kbps"], ["normal", "Normal, 128 kbps"], ["low", "Low, 64 kbps"],
    ["mp3_high", "MP3, 320 kbps"], ["mp3_normal", "MP3, 192 kbps"], ["mp3_low", "MP3, 128 kbps"],
  ];
  const NETWORKS = [["wifi", "At home"], ["mobile", "On mobile data"]] as const;

  let now: Settings | undefined = $state.raw();
  const load = async (): Promise<void> => {
    now = must(await api.GET("/api/me/settings"));
  };
  async function set(patch: Schemas["UserSettingsPatch"]): Promise<void> {
    now = must(await api.PATCH("/api/me/settings", { body: patch }));
    if ("show_hidden" in patch) changes.saw("library");
  }
  /** What the server sends when nothing was chosen. */
  const usual: Schemas["StreamQuality"] = { wifi: "original", mobile: "normal" };
  const sent = $derived({ ...usual, ...now?.stream_quality });
  const quality = (v: string): Quality => QUALITIES.find(([q]) => q === v)?.[0] ?? "original";
</script>

<fieldset>
  <legend>Shuffle</legend>
  {#each SHUFFLERS as [how, label] (how)}
    <label class="choice"><input type="radio" name="shuffler" checked={player.shuffler === how} onchange={() => { player.setShuffler(how); }} />{label}</label>
  {/each}
</fieldset>
<Load {load}>
  {#if now !== undefined}
    {@const s = now}
    <fieldset>
      <legend>Sound quality</legend>
      <p class="line">For your apps. This browser plays the files as they are.</p>
      {#each NETWORKS as [net, label] (net)}
        <label class="choice">{label}
          <select class="field" value={sent[net]} onchange={(e) => { notices.attempt(set({ stream_quality: { ...sent, [net]: quality(e.currentTarget.value) } })); }}>
            {#each QUALITIES as [q, name] (q)}<option value={q}>{name}</option>{/each}
          </select>
        </label>
      {/each}
    </fieldset>
    <fieldset>
      <legend>Library</legend>
      <label class="choice"><input type="checkbox" checked={s.show_hidden} onchange={(e) => { notices.attempt(set({ show_hidden: e.currentTarget.checked })); }} />Show songs and albums whose files are gone</label>
    </fieldset>
  {/if}
</Load>

<style>
  .line {
    flex-basis: 100%;
    color: var(--ink-soft);
  }
</style>
