<script lang="ts">
  // What one bought on Bandcamp [G-219]: one's own account there, and bringing the albums into the library.
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must, mustBeDone, Refused } from "../lib/data";
  import { ago, count, span } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { ask } from "../lib/ui/ask.svelte";
  import DownloadTabs from "../lib/ui/DownloadTabs.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  type Mine = Schemas["BandcampDto"];
  type Purchase = Schemas["PurchaseDto"];
  const SAID: Record<Purchase["state"], string> = { there: "", waiting: "On its way", done: "In your library", failed: "It didn’t come" };
  /** While something is on its way the page asks again so often. */
  const AGAIN = 5000;

  let cookie = $state("");
  let turn = $state(0);

  async function load(): Promise<Mine | null> {
    try {
      return must(await api.GET("/api/bandcamp"));
    } catch (e) {
      if (e instanceof Refused && e.status === 404) return null;
      throw e;
    }
  }

  async function connect(): Promise<void> {
    must(await api.PUT("/api/bandcamp", { body: { cookie: cookie.trim() } }));
    cookie = "";
    turn++;
  }
  async function fetchThem(purchases: string[] | null): Promise<void> {
    must(await api.POST("/api/bandcamp/fetch", { body: { purchases } }));
    turn++;
  }
  async function automatic(on: boolean): Promise<void> {
    must(await api.PATCH("/api/bandcamp", { body: { automatic: on } }));
    turn++;
  }
  async function disconnect(name: string): Promise<void> {
    const text = `chorus forgets ${name}’s sign-in and the list of purchases. The music that came stays in your library.`;
    if (!(await ask.sure({ title: "Disconnect Bandcamp?", text, action: "Disconnect" }))) return;
    mustBeDone(await api.DELETE("/api/bandcamp"));
    turn++;
  }

  const busy = (m: Mine): boolean => m.purchases.some((p) => p.state === "waiting" && (p.reason ?? null) === null) || ((m.looked_at ?? null) === null && (m.failure ?? null) === null);
  const again = (at: number | null | undefined): string => (at === null || at === undefined ? "" : at - Date.now() < 60_000 ? " chorus tries again soon." : ` chorus tries again in ${span(at - Date.now())}.`);
  function said(p: Purchase): string {
    const why = p.reason ?? "";
    if (why === "") return SAID[p.state];
    return p.state === "waiting" ? `Not yet: ${why}.${again(p.next_try_at)}` : `${SAID[p.state]}: ${why}`;
  }

  function watch(m: Mine): () => void {
    const timer = busy(m) ? setTimeout(() => { turn++; }, AGAIN) : undefined;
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
  <p class="soft">It lets chorus act as you at Bandcamp. The server keeps it encrypted and sends it only to Bandcamp. Signing out there ends it.</p>
{/snippet}

<PageHead title="Downloads" />
<DownloadTabs />
<Load waiting="Loading…" on={`${String(turn)}:${String(changes.library)}`} {load}>
  {#snippet children(mine)}
    <div class="settings">
      {#if mine === null}
        <p>Music you bought on Bandcamp comes into your library in full quality.</p>
        {@render form("Connect")}
      {:else}
        {@const left = mine.purchases.filter((p) => p.state === "there" || p.state === "failed")}
        <div {@attach () => watch(mine)}>
          <p>
            Connected as <b>{mine.name}</b>{#if mine.looked_at !== null && mine.looked_at !== undefined}<span class="soft"> · {count(mine.purchases.length, "purchase")}, looked at {ago(mine.looked_at)}</span>{/if}
            <button type="button" class="quiet small" onclick={() => { notices.attempt(disconnect(mine.name)); }}>Disconnect</button>
          </p>
          {#if mine.failure !== null && mine.failure !== undefined}
            <p role="status" class="warn">Nothing comes from Bandcamp now: {mine.failure}.{again(mine.next_look_at)}</p>
            {#if mine.next_look_at === null || mine.next_look_at === undefined}{@render form("Connect again")}{/if}
          {:else if mine.looked_at === null || mine.looked_at === undefined}
            <p role="status">Reading your purchases…</p>
          {/if}
          <label><input type="checkbox" checked={mine.automatic} onchange={(e) => { notices.attempt(automatic(e.currentTarget.checked)); }} /> What I buy from now on comes by itself</label>
          {#if left.length > 0}<button type="button" class="go" onclick={() => { notices.attempt(fetchThem(null)); }}>Bring {count(left.length, "purchase")} into the library</button>{/if}
          <ul>
            {#each mine.purchases as p (p.id)}
              <li>
                <span class="what"><b class="cut">{p.title === "" ? "A purchase without a name" : p.title}</b><small class="cut">{p.artist}</small>{#if said(p) !== ""}<small role="status">{said(p)}</small>{/if}</span>
                {#if p.state !== "waiting"}<button type="button" class="quiet small" aria-label="{p.state === "done" ? "Bring again" : "Bring"} {p.title}" onclick={() => { notices.attempt(fetchThem([p.id])); }}>{p.state === "there" ? "Bring" : p.state === "failed" ? "Try again" : "Again"}</button>{/if}
              </li>
            {/each}
          </ul>
        </div>
      {/if}
    </div>
  {/snippet}
</Load>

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
