<script lang="ts">
  // One's own account at Bandcamp [G-219]. What was bought there stands in the library and streams; whoever may add files
  // downloads it from the album's own menu.
  import { api } from "../../api/client";
  import { bandcamp, type Mine } from "../../bandcamp.svelte";
  import { changes } from "../../changes.svelte";
  import { curation } from "../../curation.svelte";
  import { must, mustBeDone } from "../../data";
  import { ago, count, span } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Load from "../Load.svelte";

  /** While albums are still coming the page asks again so often. */
  const AGAIN = 5000;
  let cookie = $state("");
  let turn = $state(0);
  const load = (): Promise<Mine | null> => bandcamp.load();

  async function connect(): Promise<void> {
    must(await api.PUT("/api/bandcamp", { body: { cookie: cookie.trim() } }));
    cookie = "";
    turn++;
  }
  async function automatic(on: boolean): Promise<void> {
    must(await api.PATCH("/api/bandcamp", { body: { automatic: on } }));
    turn++;
  }
  async function fetchThem(purchases: string[]): Promise<void> {
    must(await api.POST("/api/bandcamp/fetch", { body: { purchases } }));
    turn++;
  }
  async function disconnect(name: string): Promise<void> {
    const text = `chorus forgets ${name}’s sign-in. The albums stay in your library until you take their heart away.`;
    if (!(await ask.sure({ title: "Disconnect Bandcamp?", text, action: "Disconnect" }))) return;
    mustBeDone(await api.DELETE("/api/bandcamp"));
    turn++;
  }

  const none = (x: unknown): x is null | undefined => x === null || x === undefined;
  const again = (at: number | null | undefined): string => (none(at) ? "" : at - Date.now() < 60_000 ? " chorus tries again soon." : ` chorus tries again in ${span(at - Date.now())}.`);
  const coming = (m: Mine): boolean => (none(m.looked_at) || m.to_come > 0) && (m.failure ?? null) === null;
  function told(m: Mine): string {
    if (none(m.looked_at)) return "Reading what you bought…";
    if (m.to_come > 0) return `${count(m.purchases.length, "purchase")}; ${String(m.to_come)} still on the way into your library`;
    return `${count(m.purchases.length, "purchase")} in your library, looked at ${ago(m.looked_at)}`;
  }
  function watch(m: Mine): () => void {
    const timer = coming(m) ? setTimeout(() => { turn++; }, AGAIN) : undefined;
    return () => { clearTimeout(timer); };
  }
</script>

{#snippet form(action: string)}
  <ol>
    <li>Sign in at <a href="https://bandcamp.com/login" target="_blank" rel="noopener">bandcamp.com</a> in this browser, on a computer.</li>
    <li>On that page press F12, open <b>Application</b> (in Firefox <b>Storage</b>), then <b>Cookies</b> and <b>https://bandcamp.com</b>.</li>
    <li>Copy the value of the cookie <b>identity</b> and paste it here.</li>
  </ol>
  <form onsubmit={(e) => { notices.submit(e, () => connect()); }}>
    <input class="field" type="password" aria-label="Bandcamp cookie" placeholder="Value of the cookie “identity”" autocomplete="off" bind:value={cookie} />
    <button type="submit" class="go" disabled={cookie.trim() === ""}>{action}</button>
  </form>
  <p class="soft">In the Android app you just sign in on Bandcamp’s own page: Settings, Bandcamp. The server keeps the sign-in encrypted and sends it only to Bandcamp. Signing out there ends it.</p>
{/snippet}

<fieldset>
  <legend>Bandcamp</legend>
  <Load on={`${String(turn)}:${String(changes.library)}`} {load}>
    {#snippet children(mine)}
      {#if mine === null}
        <p>The albums you bought there appear in your library, and stream right away.{curation.adds ? " You can download them from their menu." : ""}</p>
        <details><summary>Connect Bandcamp</summary>{@render form("Connect")}</details>
      {:else}
        <div {@attach () => watch(mine)}>
          <ul>
            <li>
              <span class="what"><b class="cut">{mine.name}</b><small role="status">{told(mine)}</small></span>
              <button type="button" class="quiet small" onclick={() => { notices.attempt(disconnect(mine.name)); }}>Disconnect</button>
            </li>
            {#each mine.purchases.filter((p) => p.state === "failed") as p (p.id)}
              <li>
                <span class="what"><b class="cut">{p.title === "" ? "A purchase without a name" : p.title}</b><small>Couldn’t be downloaded: {p.reason}</small></span>
                <button type="button" class="quiet small" aria-label="Try {p.title} again" onclick={() => { notices.attempt(fetchThem([p.id])); }}>Try again</button>
              </li>
            {/each}
          </ul>
          {#if !none(mine.failure)}
            <p role="status" class="warn">Nothing new comes from Bandcamp now: {mine.failure}.{again(mine.next_look_at)}</p>
            {#if none(mine.next_look_at)}{@render form("Connect again")}{/if}
          {/if}
          {#if curation.adds}<label><input type="checkbox" checked={mine.automatic} onchange={(e) => { notices.attempt(automatic(e.currentTarget.checked)); }} /> Download what I buy from now on</label>{/if}
        </div>
      {/if}
    {/snippet}
  </Load>
</fieldset>

<style>
  ol {
    display: grid;
    gap: 6px;
    margin: 0;
    padding-inline-start: 22px;
    list-style: decimal;
  }
  ol a {
    text-decoration: underline;
  }
</style>
