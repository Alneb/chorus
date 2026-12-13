<script lang="ts">
  // For administrators: who may sign in, where the music is, and what the server does on its own.
  import PageHead from "../lib/ui/PageHead.svelte";
  import Folders from "../lib/ui/server/Folders.svelte";
  import Options from "../lib/ui/server/Options.svelte";
  import Streams from "../lib/ui/server/Streams.svelte";
  import Users from "../lib/ui/server/Users.svelte";
  import Work from "../lib/ui/server/Work.svelte";
  const { user }: { user: string } = $props();
</script>

<PageHead title="Server" />
<div class="settings">
  <Folders />
  <Users me={user} />
  <Options />
  <Streams />
  <Work />
</div>
