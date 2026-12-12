<script lang="ts">
  // Songs found at the stream sources. Playing one adds it as a stream; no file is kept.
  import { api, type Schemas } from "../api/client";
  import { learn, must, type Track } from "../data";
  import { clock, provider } from "../format";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { songMenu } from "./actions";
  import Icon from "./Icon.svelte";
  import Load from "./Load.svelte";
  const { q }: { q: string } = $props();
  type Hit = Schemas["RemoteHitDto"];
  let busy: string | undefined = $state();

  const load = async (): Promise<Schemas["DiscoverSearch"]> =>
    must(await api.GET("/api/discover/search", { params: { query: { q, limit: 12 } } }));
  const playable = (h: Hit): boolean => h.hit !== null && h.hit !== undefined;

  async function fetched(h: Hit): Promise<Track> {
    if (h.hit === null || h.hit === undefined) throw new Error("only songs play");
    busy = h.provider_ref;
    try {
      const { track } = must(await api.POST("/api/discover/materialise", { body: { hit: h.hit } }));
      learn([track]);
      return track;
    } finally {
      busy = undefined;
    }
  }
</script>

<section>
  <h2>From your stream sources</h2>
  <Load {load}>
    {#snippet children(r)}
      {@const songs = r.hits.filter(playable)}
      {#each r.providers.filter((p) => p.outcome !== "ok") as p (p.provider)}
        <p><small>{provider(p.provider)}: {p.message ?? p.outcome}</small></p>
      {/each}
      <ul>
        {#each songs as h (h.provider + h.provider_ref)}
          <li>
            <button type="button" class="round" disabled={busy !== undefined} aria-label="Play {h.title}" onclick={() => { notices.attempt(fetched(h).then((t) => { player.play({ kind: "tracks" }, [t.id]); })); }}>
              <Icon name="play" fill size={16} />
            </button>
            <span><b class="cut">{h.title}</b><small class="cut">{h.artists.join(", ")}</small></span>
            <small class="cut from">{busy === h.provider_ref ? "Getting it ready…" : provider(h.provider)}</small>
            <small class="figures">{clock(h.duration_ms)}</small>
            <button type="button" class="round" aria-label="More about {h.title}" onclick={(e) => { notices.attempt(fetched(h).then((t) => { songMenu(e, [t]); })); }}>
              <Icon name="more" />
            </button>
          </li>
        {:else}
          <li class="none"><small>{r.providers.length === 0 ? "No stream sources are set up on this server." : "Nothing found."}</small></li>
        {/each}
      </ul>
    {/snippet}
  </Load>
</section>

<style>
  section {
    padding: 14px 28px 28px;
  }
  ul {
    margin: 8px -10px 0;
  }
  li {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr) 130px 48px 40px;
    gap: 12px;
    align-items: center;
    min-height: 52px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  li:hover {
    background: var(--hover);
  }
  .none {
    display: block;
  }
  @media (max-width: 720px) {
    section {
      padding-inline: 18px;
    }
    li {
      grid-template-columns: 40px 1fr auto 40px;
    }
    .from {
      display: none;
    }
  }
</style>
