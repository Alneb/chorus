<script lang="ts">
  // For administrators (docs/design/SERVER-PAGE.md): the server at a glance, then one tab per concern.
  import type { Schemas } from "../lib/api/client";
  import { href } from "../lib/router.svelte";
  import { openInSight } from "../lib/ui/tabs";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Apps from "../lib/ui/server/Apps.svelte";
  import Folders from "../lib/ui/server/Folders.svelte";
  import Health from "../lib/ui/server/Health.svelte";
  import Jobs from "../lib/ui/server/Jobs.svelte";
  import Log from "../lib/ui/server/Log.svelte";
  import Options from "../lib/ui/server/Options.svelte";
  import Overview from "../lib/ui/server/Overview.svelte";
  import Storage from "../lib/ui/server/Storage.svelte";
  import Streams from "../lib/ui/server/Streams.svelte";
  import Users from "../lib/ui/server/Users.svelte";
  import Work from "../lib/ui/server/Work.svelte";
  type Tab = Schemas["ServerTab"];
  const { user, tab }: { user: string; tab: Tab } = $props();
  const TABS: [Tab, string][] = [["library", "Library"], ["people", "People & apps"], ["sources", "Sources"], ["settings", "Settings"], ["activity", "Activity"]];
</script>

<PageHead title="Server" />
<div class="settings">
  <Overview />
  <nav class="tabs" aria-label="Server" {@attach openInSight}>
    {#each TABS as [t, name] (t)}
      <a href={href({ page: "server", tab: t })} aria-current={t === tab ? "page" : undefined}>{name}</a>
    {/each}
  </nav>
  {#if tab === "library"}
    <Folders />
    <Storage />
  {:else if tab === "people"}
    <Users me={user} />
    <Apps />
  {:else if tab === "sources"}
    <Health />
    <Streams />
  {:else if tab === "settings"}
    <Options />
  {:else}
    <Work />
    <Jobs />
    <Log />
  {/if}
</div>
