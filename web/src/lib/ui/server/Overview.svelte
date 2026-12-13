<script lang="ts">
  // The server at a glance, and what needs looking at (each problem opens the tab that deals with it).
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count, since, size } from "../../format";
  import { href } from "../../router.svelte";
  import Load from "../Load.svelte";
  let it: Schemas["ServerOverview"] | undefined = $state.raw();
  const load = async (): Promise<void> => { it = must(await api.GET("/api/admin/overview")); };
</script>

<Load {load}>
  {#if it !== undefined}
    <section class="overview" aria-label="Overview">
      <dl>
        <div><dt>Library</dt><dd>{count(it.library.albums, "album")} · {count(it.library.songs, "song")}</dd></div>
        {#each it.disks as d (d.label)}
          <div><dt>{d.label}</dt><dd>{size(d.free_bytes)} free of {size(d.total_bytes)}</dd></div>
        {/each}
        <div><dt>People</dt><dd>{count(it.people, "person", "people")} · {count(it.apps, "app")}</dd></div>
        <div><dt>chorus {it.version}</dt><dd>running for {since(it.started_at)}{it.scanning ? " · scanning now" : ""}</dd></div>
      </dl>
      {#if it.problems.length === 0}
        <p class="well">All is well.</p>
      {:else}
        <ul class="problems">
          {#each it.problems as p (p.title)}
            <li><a href={href({ page: "server", tab: p.tab })}><b>{p.title}</b>{#if p.detail !== ""}<small>{p.detail}</small>{/if}</a></li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}
</Load>

<style>
  .overview {
    display: grid;
    gap: 14px;
    padding: 16px 18px;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: var(--hover);
  }
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: 12px 22px;
    margin: 0;
  }
  dt {
    color: var(--ink-soft);
    font-size: 13px;
  }
  dd {
    margin: 2px 0 0;
    font-weight: 600;
  }
  .well {
    margin: 0;
    color: var(--ink-soft);
  }
  .problems {
    display: grid;
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .problems a {
    display: grid;
    padding: 8px 12px;
    border-left: 3px solid var(--accent);
    border-radius: 6px;
    background: var(--panel);
    color: inherit;
    text-decoration: none;
  }
  .problems small {
    color: var(--ink-soft);
  }
</style>
