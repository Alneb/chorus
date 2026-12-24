<script lang="ts">
  // The server at a glance, and what needs looking at (each problem opens the tab that deals with it).
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count, since, size } from "../../format";
  import { href } from "../../router.svelte";
  import Load from "../Load.svelte";
  /** `aside`: beside a tab about something else, where a phone shows only what is wrong. */
  const { aside }: { aside: boolean } = $props();
  let it: Schemas["ServerOverview"] | undefined = $state.raw();
  const load = async (): Promise<void> => { it = must(await api.GET("/api/admin/overview")); };
</script>

<Load {load}>
  {#if it !== undefined}
    <section class="overview" class:aside aria-label="Overview">
      <dl>
        <div><dt>Library</dt><dd>{count(it.library.albums, "album")} · {count(it.library.songs, "song")}</dd></div>
        {#each it.disks as d (d.label)}
          <div><dt>{d.label}</dt><dd>{size(d.free_bytes)} free of {size(d.total_bytes)}<meter min="0" max={d.total_bytes} value={d.total_bytes - d.free_bytes} aria-label="{d.label}: used"></meter></dd></div>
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
    gap: 12px;
    padding: 0 28px 22px;
  }
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: 12px;
    margin: 0;
  }
  dl div {
    padding: 14px 18px;
    border-radius: var(--radius-panel);
    background: var(--card);
  }
  dt {
    font-size: var(--size-small);
  }
  dd {
    margin: 4px 0 0;
    font-weight: 600;
  }
  meter {
    width: 100%;
    height: 6px;
    margin-top: 6px;
  }
  .well {
    margin: 0;
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    .overview {
      padding-inline: 18px;
    }
    dl {
      grid-template-columns: 1fr 1fr;
    }
    .aside dl,
    .aside .well,
    .aside:not(:has(.problems)) {
      display: none;
    }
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
    padding: 12px 18px;
    border-left: 4px solid var(--accent);
    border-radius: var(--radius-control);
    background: var(--card);
    color: inherit;
    text-decoration: none;
  }
  .problems small {
    color: var(--ink-soft);
  }
</style>
