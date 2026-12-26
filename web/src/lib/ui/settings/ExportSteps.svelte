<script lang="ts">
  // How to get one's history out of another service, step by step.
  import type { Schemas } from "../../api/client";
  const { of }: { of: Schemas["ImportFormat"] } = $props();
</script>

{#snippet page(to: string, name: string)}<a href={to} target="_blank" rel="noopener">{name}</a>{/snippet}

{#if of === "spotify"}
  <ol>
    <li>Open {@render page("https://www.spotify.com/account/privacy/", "your privacy page at Spotify")} and go down to “Download your data”.</li>
    <li>Tick only <b>Extended streaming history</b>. “Account data” comes sooner, but holds a single year.</li>
    <li>Press “Request data”, and confirm it in the mail Spotify sends you.</li>
    <li>Wait: Spotify takes up to 30 days, often fewer. A second mail then has the download.</li>
    <li>Choose the zip below as it is. There is no need to unpack it.</li>
  </ol>
{:else if of === "youtube_music"}
  <ol>
    <li>Open {@render page("https://takeout.google.com/", "Google Takeout")} with the account you listen with, and press “Deselect all”.</li>
    <li>Tick <b>YouTube and YouTube Music</b>, far down the list.</li>
    <li>Press “All YouTube data included”, deselect all and tick only <b>history</b> and <b>playlists</b>. Leave <b>videos</b> off: your own videos can make it many gigabytes.</li>
    <li>Press “Multiple formats” and change <b>History</b> from HTML to <b>JSON</b>. It is the surest to read.</li>
    <li>Press “Next step”, then “Create export”. Google sends a mail when it is ready, mostly within hours.</li>
    <li>Choose the zip below as it is. There is no need to unpack it. For the playlists in it, choose the same zip under <b>Playlists → New playlist → Import playlists…</b></li>
  </ol>
{:else if of === "listenbrainz"}
  <ol>
    <li>Open {@render page("https://listenbrainz.org/settings/export/", "the export page of ListenBrainz")} and ask for your data.</li>
    <li>Choose the zip below as it is.</li>
  </ol>
{:else if of === "lastfm"}
  <p>Last.fm has no download of its own. An export tool that saves the answers of its <code>user.getRecentTracks</code> as JSON makes the file.</p>
{:else}
  <p>Export your scrobbles in Maloja’s admin pages, and choose the <code>maloja_export_….json</code> below.</p>
{/if}

<style>
  ol {
    display: grid;
    flex-basis: 100%;
    gap: 6px;
    margin: 0;
    padding-inline-start: 22px;
    list-style: decimal;
  }
  a {
    text-decoration: underline;
  }
</style>
