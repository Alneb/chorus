<script lang="ts">
  // For administrators (docs/design/SERVER-PAGE.md): the server at a glance, then one tab per concern.
  import type { Schemas } from "../lib/api/client";
  import { href } from "../lib/router.svelte";
  import type { IconName } from "../lib/ui/icons";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Sections from "../lib/ui/Sections.svelte";
  import Apps from "../lib/ui/server/Apps.svelte";
  import Discs from "../lib/ui/server/Discs.svelte";
  import Folders from "../lib/ui/server/Folders.svelte";
  import Health from "../lib/ui/server/Health.svelte";
  import Jobs from "../lib/ui/server/Jobs.svelte";
  import Log from "../lib/ui/server/Log.svelte";
  import Reports from "../lib/ui/server/Reports.svelte";
  import Options from "../lib/ui/server/Options.svelte";
  import Overview from "../lib/ui/server/Overview.svelte";
  import Storage from "../lib/ui/server/Storage.svelte";
  import Streams from "../lib/ui/server/Streams.svelte";
  import Users from "../lib/ui/server/Users.svelte";
  import Work from "../lib/ui/server/Work.svelte";
  type Tab = Schemas["ServerTab"];
  const { user, tab }: { user: string; tab: Tab } = $props();
  const TABS: [Tab, string, IconName][] = [["library", "Library", "folder"], ["people", "People & apps", "person"], ["sources", "Sources", "globe"], ["settings", "Settings", "settings"], ["activity", "Activity", "history"]];
</script>

<div class="copyable">
<PageHead title="Server" />
<Overview aside={tab !== "library"} />
<Sections label="Server" tabs={TABS.map(([t, name, icon]) => ({ to: href({ page: "server", tab: t }), name, icon, open: t === tab }))}>
  {#if tab === "library"}
    <Folders />
    <Discs />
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
    <Reports />
    <Log />
  {/if}
</Sections>
</div>

<style>
  /* What went wrong is there to be copied: into a search, or to whoever helps. */
  .copyable {
    display: contents;
    user-select: text;
  }
</style>
