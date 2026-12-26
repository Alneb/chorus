<script lang="ts">
  // What the server keeps for this user on every device: how to shuffle, how songs are sent.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { curation } from "../../curation.svelte";
  import { must } from "../../data";
  import { notices } from "../../notices.svelte";
  import { player } from "../../player";
  import { QUALITIES, type Quality } from "../../quality";
  import { href } from "../../router.svelte";
  import { SHUFFLERS } from "../actions";
  import GoOn from "../GoOn.svelte";
  import Load from "../Load.svelte";
  type Settings = Schemas["UserSettingsDto"];
  const NETWORKS = [["wifi", "At home, and in this browser"], ["mobile", "On mobile data"]] as const;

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

<Load {load}>
  {#if now !== undefined}
    <fieldset>
      <legend>Sound quality</legend>
      <p>For all your apps. A lower one uses less data.</p>
      {#each NETWORKS as [net, label] (net)}
        <label class="choice">{label}
          <select class="field" value={sent[net]} onchange={(e) => { notices.save(e.currentTarget, sent[net], set({ stream_quality: { ...sent, [net]: quality(e.currentTarget.value) } })); }}>
            {#each QUALITIES as [q, name] (q)}<option value={q}>{name}</option>{/each}
          </select>
        </label>
      {/each}
    </fieldset>
  {/if}
</Load>
<fieldset>
  <legend>Shuffle and queue</legend>
  <label class="choice">When shuffling
    <select class="field" value={player.shuffler} onchange={(e) => { const how = SHUFFLERS.find(([h]) => h === e.currentTarget.value)?.[0]; if (how !== undefined) player.setShuffler(how); }}>
      {#each SHUFFLERS as [how, label] (how)}<option value={how}>{label}</option>{/each}
    </select>
  </label>
  <GoOn />
  <p>Songs and artists you never want to hear again are under <a href={href({ page: "learned" })}>What it learned</a>.</p>
</fieldset>
{#if now !== undefined}
  {@const s = now}
  <fieldset>
    <legend>Library</legend>
    {#if curation.adds}<label class="choice"><input type="checkbox" checked={s.like_owns} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, set({ like_owns: e.currentTarget.checked })); }} />Download a song to the server when I love it</label>{/if}
    <label class="choice"><input type="checkbox" checked={s.lb_weeklies} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, set({ lb_weeklies: e.currentTarget.checked })); }} />Bring in the playlists ListenBrainz makes for me</label>
    <label class="choice"><input type="checkbox" checked={s.show_hidden} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, set({ show_hidden: e.currentTarget.checked })); }} />Show songs and albums I hid</label>
  </fieldset>
{/if}
