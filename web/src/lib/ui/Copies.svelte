<script lang="ts">
  // The files and streams of a song. One plays by default; the user can settle on another.
  import { api, type Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { must } from "../data";
  import { clock, provider } from "../format";
  import { notices } from "../notices.svelte";
  type Copy = Schemas["CopyDto"];
  const { recording, copies, albums = [] }: { recording: Schemas["RecordingUid"]; copies: readonly Copy[]; albums?: readonly Schemas["AppearanceDto"][] } = $props();

  const ORIGIN: Partial<Record<Schemas["Provenance"], string>> = {
    rip: "ripped from a disc", rip_verified: "ripped from a disc, verified", transcode: "converted", download: "downloaded",
    purchase: "bought", stream_cache: "kept from a stream", upload: "uploaded", capture: "recorded",
  };
  const SERVICES: Record<Schemas["Service"], string> = {
    spotify: "Spotify", ytmusic: "YouTube Music", youtube: "YouTube", soundcloud: "SoundCloud", bandcamp: "Bandcamp", deezer: "Deezer", tidal: "Tidal", qobuz: "Qobuz", itunes: "iTunes",
  };
  const PROVIDERS = ["ytmusic", "youtube", "soundcloud", "bandcamp"] as const;

  function place(c: Copy): string {
    const from = PROVIDERS.find((p) => p === c.provider);
    return from === undefined ? (c.path?.split("/").at(-1) ?? "") : provider(from);
  }

  /** "downloaded from Spotify", "bought", "ripped from a disc". */
  function origin(c: Copy): string {
    const how = ORIGIN[c.provenance] ?? "";
    return c.service === null || c.service === undefined ? how : `${how === "" ? "came" : how} from ${SERVICES[c.service]}`;
  }

  /** The album a copy was found on, when the song is on others too: a choice can be for that album alone. */
  const album = (c: Copy): Schemas["AppearanceDto"] | undefined => (albums.length > 1 ? albums.find((a) => a.edition === c.found_on_edition) : undefined);

  function quality(c: Copy): string {
    // A stream's codec is the provider's usual one until it first plays: don't state it as fact.
    const parts = c.codec_known === false ? [] : [c.codec.replaceAll("_", " ").toUpperCase()];
    if (c.bit_depth !== null && c.bit_depth !== undefined && c.lossless) parts.push(`${String(c.bit_depth)} bit`);
    if (c.sample_rate !== null && c.sample_rate !== undefined) parts.push(`${String(c.sample_rate / 1000)} kHz`);
    if (c.bitrate_kbps !== null && c.bitrate_kbps !== undefined && !c.lossless) parts.push(`${String(c.bitrate_kbps)} kbps`);
    if (c.media === "video") parts.push("video");
    return parts.join(" · ");
  }

  /** `on`: one album's edition, else wherever the song is. */
  async function pin(c: Copy, on?: Schemas["ReleaseUid"]): Promise<void> {
    const path = { recording };
    const chosen = on === undefined ? c.pinned : (c.pinned_on?.includes(on) ?? false);
    must(
      chosen
        ? await api.DELETE("/api/copy-pins/{recording}", { params: { path, query: on === undefined ? {} : { edition: on } } })
        : await api.PUT("/api/copy-pins/{recording}", { params: { path }, body: { copy: c.id, edition: on ?? null } }),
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
          <small class="cut" title={c.path}>{[place(c), origin(c), clock(c.duration_ms)].filter((x) => x !== "").join(" · ")}</small>
        </span>
        <span class="state">{c.status !== "present" ? "missing" : c.plays_by_default ? (c.pinned ? "plays, your choice" : "plays") : ""}</span>
        {#if c.web_url}<a class="quiet small" href={c.web_url} target="_blank" rel="noreferrer">Open its page</a>{/if}
        {#if copies.length > 1 && c.status === "present"}
          <button type="button" class="quiet small" onclick={() => { notices.attempt(pin(c)); }}>{c.pinned ? "Let chorus choose" : "Always play this"}</button>
          {@const a = album(c)}
          {#if a !== undefined}
            {@const here = c.pinned_on?.includes(a.edition) ?? false}
            <button type="button" class="quiet small" title={here ? `Now it plays on ${a.edition_title}, whatever plays elsewhere` : `Play this one on ${a.edition_title} only`} onclick={() => { notices.attempt(pin(c, a.edition)); }}>{here ? "No longer for this album" : `Only on ${a.edition_title}`}</button>
          {/if}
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
