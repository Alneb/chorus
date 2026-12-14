<script lang="ts">
  // Three groups (STYLE.md §6): the song; the controls over the position; where and how loud.
  import { formatFrom } from "../format";
  import { player } from "../player";
  import { prefs, type Panel } from "../prefs.svelte";
  import { href, router } from "../router.svelte";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  import Heart from "./Heart.svelte";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";
  import { openMenu } from "./actions";
  import Position from "./Position.svelte";
  import Transport from "./Transport.svelte";

  const { phone }: { phone: boolean } = $props();
  const t = $derived(player.track);
  const where = $derived(player.devices.find((d) => d.chosen)?.name ?? (player.elsewhere ? "Another device" : "This browser"));

  function panel(to: Panel): void {
    const same = prefs.panel === to;
    prefs.panel = to;
    if (prefs.layout === "wide" && (router.route.page !== "now" || same)) router.go({ page: "now" });
  }

  function devices(e: MouseEvent): void {
    menu.open(
      e,
      player.devices.map((d) => ({
        label: d.name,
        icon: "device",
        checked: d.chosen,
        act: () => {
          player.transfer(d.id);
        },
      })),
    );
  }
</script>

{#if phone}
  <div class="mini">
    <a class="song" href="/now">
      <span class="pic"><Cover url={t?.cover_url} name={t?.album ?? ""} size={44} /></span>
      <span><b class="cut">{t?.title ?? "Nothing playing"}</b><small class="cut">{player.elsewhere ? where : (t?.artist ?? "")}</small></span>
    </a>
    <button type="button" class="round" aria-label={player.playing ? "Pause" : "Play"} disabled={t === undefined} onclick={player.toggle}>
      <Icon name={player.playing ? "pause" : "play"} fill size={22} />
    </button>
    <button type="button" class="round" aria-label="Next" disabled={t === undefined} onclick={player.next}>
      <Icon name="next" fill />
    </button>
    <span class="done" style:width="{player.duration === 0 ? 0 : (player.position / player.duration) * 100}%"></span>
  </div>
{:else}
  <div class="bar" role="region" aria-label="Player">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="song" oncontextmenu={(e) => { if (t !== undefined) openMenu(e, { kind: "songs", tracks: [t], place: { in: "playing" } }); }}>
      <a class="pic" href="/now" aria-label="Now playing"><Cover url={t?.cover_url} name={t?.album ?? ""} size={76} /></a>
      {#if t !== undefined}
        <span class="about">
          <a class="title cut" href={href({ page: "album", id: t.album_id })}>{t.title}<Latin text={t.title} /></a>
          <small class="cut">
            {#if t.artist_id === null || t.artist_id === undefined}{t.artist}{:else}<a href={href({ page: "artist", id: t.artist_id })}>{t.artist}</a>{/if}
          </small>
          <small class="cut faint">{formatFrom(t)}</small>
        </span>
        <Heart of={{ kind: "recording", id: t.recording }} title={t.title} />
      {:else}
        <small>Nothing playing</small>
      {/if}
    </div>
    <div class="middle">
      <Transport />
      <Position />
    </div>
    <div class="place">
      <div>
        <button type="button" class="tool" aria-pressed={prefs.panel === "lyrics"} aria-label="Lyrics" title="Lyrics" onclick={() => { panel("lyrics"); }}>
          <Icon name="lyrics" />
        </button>
        <button type="button" class="tool" aria-pressed={prefs.panel === "next"} aria-label="Next songs" title="Next songs" onclick={() => { panel("next"); }}>
          <Icon name="queue" />
        </button>
        <button type="button" class="tool" class:away={player.elsewhere} aria-label="Playing on: {where}" onclick={devices}>
          <Icon name="device" /><span class="cut">{where}</span>
        </button>
      </div>
      <label class="volume">
        <Icon name="volume" />
        <input
          type="range"
          min="0"
          max="100"
          value={player.volume}
          style:--played="{player.volume}%"
          aria-label="Volume"
          oninput={(e) => { player.setVolume(e.currentTarget.valueAsNumber); }}
        />
      </label>
    </div>
  </div>
{/if}

<style>
  .bar {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(320px, 1.9fr) minmax(0, 1fr);
    gap: 28px;
    align-items: center;
    padding: 12px 18px 10px 12px;
  }
  .song {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .pic {
    flex: none;
    width: 76px;
  }
  .title {
    font: var(--weight-title) 18px/1.2 var(--font-title);
    letter-spacing: -0.02em;
  }
  a:hover {
    text-decoration: underline;
  }
  .faint {
    margin-top: 3px;
    opacity: 0.85;
  }
  .middle {
    display: grid;
    gap: 2px;
  }
  .place {
    display: grid;
    justify-items: end;
    gap: 8px;
  }
  .place > div {
    display: flex;
    gap: 4px;
    max-width: 100%;
  }
  .tool {
    display: flex;
    align-items: center;
    gap: 7px;
    height: 36px;
    padding: 0 8px;
    border-radius: var(--radius-control);
    color: var(--ink-soft);
    font-size: 13.5px;
    font-weight: 600;
  }
  .tool:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .tool[aria-pressed="true"],
  .away {
    color: var(--accent);
  }
  .volume {
    display: flex;
    align-items: center;
    gap: 10px;
    width: min(190px, 100%);
    padding-inline-end: 8px;
    color: var(--ink-soft);
  }
  @media (max-width: 1100px) {
    .tool span {
      display: none;
    }
  }
  .mini {
    position: relative;
    display: flex;
    align-items: center;
    overflow: hidden;
    margin: 0 10px 4px;
    padding: 7px;
    border-radius: 18px;
    background: color-mix(in oklab, var(--ink) 11%, var(--panel));
  }
  .mini .song {
    flex: 1;
  }
  .mini .pic {
    width: 44px;
    --cover-radius: 12px;
  }
  .mini .round {
    color: var(--ink);
  }
  .done {
    position: absolute;
    left: 0;
    bottom: 0;
    height: 3px;
    background: var(--accent);
  }
</style>
