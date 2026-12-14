<script lang="ts">
  // The files and streams of a song. One plays by default; the user can settle on another.
  import { api, type Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { must } from "../data";
  import { clock, provider } from "../format";
  import { notices } from "../notices.svelte";
  type Copy = Schemas["CopyDto"];
  const { recording, copies }: { recording: Schemas["RecordingUid"]; copies: readonly Copy[] } = $props();

  const ORIGIN: Partial<Record<Schemas["Provenance"], string>> = {
    rip: "ripped from a disc", rip_verified: "ripped from a disc, verified", transcode: "converted", download: "downloaded",
    purchase: "bought", stream_cache: "kept from a stream", upload: "uploaded", capture: "recorded",
  };
  const PROVIDERS = ["ytmusic", "youtube", "soundcloud", "bandcamp"] as const;

  function place(c: Copy): string {
    const from = PROVIDERS.find((p) => p === c.provider);
    return from === undefined ? (c.path?.split("/").at(-1) ?? "") : provider(from);
  }

  function quality(c: Copy): string {
    // A stream's codec is the provider's usual one until it first plays: don't state it as fact.
    const parts = c.codec_known === false ? [] : [c.codec.replaceAll("_", " ").toUpperCase()];
    if (c.bit_depth !== null && c.bit_depth !== undefined && c.lossless) parts.push(`${String(c.bit_depth)} bit`);
    if (c.sample_rate !== null && c.sample_rate !== undefined) parts.push(`${String(c.sample_rate / 1000)} kHz`);
    if (c.bitrate_kbps !== null && c.bitrate_kbps !== undefined && !c.lossless) parts.push(`${String(c.bitrate_kbps)} kbps`);
    if (c.media === "video") parts.push("video");
    return parts.join(" · ");
  }

  async function pin(c: Copy): Promise<void> {
    const path = { recording };
    must(
      c.pinned
        ? await api.DELETE("/api/copy-pins/{recording}", { params: { path } })
        : await api.PUT("/api/copy-pins/{recording}", { params: { path }, body: { copy: c.id } }),
    );
    changes.saw("library");
  }
</script>

<section>
  <h2>Plays from</h2>
  <ul>
    {#each copies as c (c.id)}
      <li class:gone={c.status !== "present"}>
        <span class="what">
          <b>{quality(c)}</b>
          <small class="cut" title={c.path}>{[place(c), ORIGIN[c.provenance], clock(c.duration_ms)].filter((x) => x !== undefined && x !== "").join(" · ")}</small>
        </span>
        <span class="state">{c.status !== "present" ? "missing" : c.plays_by_default ? (c.pinned ? "plays, your choice" : "plays") : ""}</span>
        {#if copies.length > 1 && c.status === "present"}
          <button type="button" class="quiet small" onclick={() => { notices.attempt(pin(c)); }}>{c.pinned ? "Let chorus choose" : "Always play this"}</button>
        {/if}
      </li>
    {:else}
      <li>Nothing here can play it.</li>
    {/each}
  </ul>
</section>

<style>
  section {
    padding: 10px 28px 30px;
  }
  ul {
    margin-top: 8px;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
    align-items: center;
    min-height: 60px;
    padding: 8px 0;
    border-bottom: 1px solid var(--line);
  }
  .what {
    display: grid;
    flex: 1 1 240px;
    min-width: 0;
  }
  .state {
    color: var(--ink-soft);
  }
  .gone {
    opacity: 0.55;
  }
  @media (max-width: 720px) {
    section {
      padding-inline: 18px;
    }
  }
</style>
