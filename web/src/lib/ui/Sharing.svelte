<script lang="ts">
  // Who else sees or changes a playlist.
  import type { Schemas } from "../api/client";
  import { notices } from "../notices.svelte";
  import { giveAway, share, type Role } from "../playlists";
  import { ask } from "./ask.svelte";
  import { menu } from "./menu.svelte";
  import Icon from "./Icon.svelte";
  interface Props { id: Schemas["PlaylistUid"]; name: string; members: readonly Schemas["MemberDto"][]; close: () => void }
  const { id, name, members, close }: Props = $props();
  const ROLES: Record<Role, string> = { viewer: "can listen", editor: "can change it" };
  let user = $state("");

  async function add(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    await share(id, user.trim(), "viewer");
    user = "";
  }

  async function hand(to: string): Promise<void> {
    const text = `“${name}” becomes ${to}'s playlist. Only they can share or delete it after that.`;
    if (await ask.sure({ title: `Give it to ${to}?`, text, action: "Give it away" })) await giveAway(id, to);
  }

  function more(e: MouseEvent, m: Schemas["MemberDto"]): void {
    const other: Role = m.role === "viewer" ? "editor" : "viewer";
    menu.open(e, [
      { label: other === "editor" ? "Let them change it" : "Only let them listen", icon: "edit", act: () => { notices.attempt(share(id, m.user, other)); } },
      { label: "Make it their playlist…", icon: "artists", act: () => { notices.attempt(hand(m.user)); } },
      { label: "Stop sharing", icon: "close", act: () => { notices.attempt(share(id, m.user, null)); } },
    ]);
  }
</script>

<section>
  <h2>Shared with <button type="button" class="round" aria-label="Close sharing" onclick={close}><Icon name="close" size={16} /></button></h2>
  <ul>
    {#each members as m (m.user)}
      <li><b>{m.user}</b><small>{ROLES[m.role]}</small><button type="button" class="round" aria-label="More about {m.user}" onclick={(e) => { more(e, m); }}><Icon name="more" /></button></li>
    {:else}
      <li><small>Nobody yet. Add someone who has an account on this server.</small></li>
    {/each}
  </ul>
  <form onsubmit={(e) => { notices.attempt(add(e)); }}>
    <input class="field" aria-label="User name" placeholder="User name" autocomplete="off" bind:value={user} />
    <button type="submit" class="quiet" disabled={user.trim() === ""}>Share</button>
  </form>
</section>

<style>
  section {
    max-width: 520px;
    margin: 0 28px 20px;
    padding: 16px 18px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  h2,
  li,
  form {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  h2 {
    justify-content: space-between;
  }
  li {
    min-height: 44px;
  }
  li small {
    flex: 1;
    color: var(--ink-soft);
  }
  form {
    margin-top: 8px;
  }
  input {
    flex: 1;
  }
</style>
