<script lang="ts">
  // The server's CD drives and the audio CDs it copied [G-483]. Nothing at all on a server that has neither.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count, day } from "../../format";
  import { notices } from "../../notices.svelte";
  import { href } from "../../router.svelte";
  import Load from "../Load.svelte";
  type Drive = Schemas["DiscDrive"];
  type Disc = Schemas["DiscCopy"];
  /** How often it is asked while a drive is at work, and while none is. */
  const [BUSY_MS, IDLE_MS] = [2_000, 15_000];
  const FEW = 5;
  let it: Schemas["Discs"] | undefined = $state.raw();
  let all = $state(false);
  const busy = $derived(it?.drives.some((d) => d.percent !== null && d.percent !== undefined || d.state === "looking" || d.state === "filing") ?? false);
  const load = async (): Promise<void> => { it = must(await api.GET("/api/admin/discs")); };

  $effect(() => {
    const timer = setInterval(() => { if (!document.hidden) load().catch(() => undefined); }, busy ? BUSY_MS : IDLE_MS);
    return () => { clearInterval(timer); };
  });

  function doing(d: Drive): string {
    const album = d.title === null || d.title === undefined ? "" : [d.artist, d.title].filter(Boolean).join(" – ");
    switch (d.state) {
      case "empty": return "Put in an audio CD to copy it";
      case "other": return "No audio CD";
      case "looking": return "Looking at the disc…";
      case "copying": return album;
      case "filing": return `${album} · nearly done`;
      case "copied": return `${album} · copied`;
      case "failed": return `Not copied: ${d.trouble ?? "it didn’t work"}`;
    }
  }

  function how(d: Disc): string {
    if (d.state === "copying") return "being copied";
    if (d.state === "waiting") return "copied again when it is put in";
    if (d.state === "failed") return d.trouble ?? "not copied";
    if (d.damaged.length > 0) return `${d.damaged.length === 1 ? "song" : "songs"} ${d.damaged.join(", ")} may have a fault: clean the disc and copy it again`;
    return d.verified === d.tracks ? `${count(d.tracks, "song")}, all checked` : `${count(d.tracks, "song")}${d.verified > 0 ? `, ${d.verified.toLocaleString()} checked` : ""}`;
  }

  async function again(d: Disc): Promise<void> {
    it = must(await api.POST("/api/admin/discs/{id}/again", { params: { path: { id: d.id } } }));
    notices.say(`${d.title}: copied again once the disc is in the drive`);
  }
</script>

<Load {load} extra>
  {#if it !== undefined && it.drives.length + it.discs.length > 0}
    <fieldset>
      <legend>Audio CDs</legend>
      <ul>
        {#each it.drives as d (d.name)}
          <li>
            <span class="what"><span>{d.model}</span><small>{doing(d)}</small></span>
            {#if d.percent !== null && d.percent !== undefined}
              <span class="use"><small>song {d.track} of {d.tracks}</small><progress max="100" value={d.percent} aria-label="Copied"></progress></span>
            {/if}
          </li>
        {/each}
        {#each all ? it.discs : it.discs.slice(0, FEW) as d (d.id)}
          <li>
            <span class="what">
              <span>{#if d.album !== null && d.album !== undefined}<a href={href({ page: "album", id: d.album })}>{d.title}</a>{:else}{d.title}{/if}</span>
              <small>{d.artist} · {day(d.at)} · {how(d)}</small>
            </span>
            {#if d.tell_url !== null && d.tell_url !== undefined}<a class="quiet small" href={d.tell_url} target="_blank" rel="noreferrer">Name it at MusicBrainz</a>{/if}
            {#if d.state === "failed" || (d.state === "done" && (d.damaged.length > 0 || d.tell_url))}
              <button type="button" class="quiet small" onclick={() => { notices.attempt(again(d)); }}>Copy again</button>
            {/if}
          </li>
        {/each}
      </ul>
      {#if !all && it.discs.length > FEW}<button type="button" class="quiet small" onclick={() => { all = true; }}>Show all {it.discs.length}</button>{/if}
    </fieldset>
  {/if}
</Load>

<style>
  .use {
    display: grid;
    min-width: 150px;
  }
  progress {
    width: 100%;
    height: 6px;
  }
</style>
