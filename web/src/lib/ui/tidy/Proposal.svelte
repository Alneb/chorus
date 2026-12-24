<script lang="ts">
  // The album of another place (MusicBrainz) that one of ours may be.
  import type { Schemas } from "../../api/client";
  import { count } from "../../format";
  import { source, where } from "../../tidy";
  import Cover from "../Cover.svelte";
  const { it }: { it: Schemas["ProposalDto"] } = $props();
  const name = $derived(it.title ?? "No name");
  const facts = $derived([it.date ?? "", it.tracks === null || it.tracks === undefined ? "" : count(it.tracks, "song"), it.format ?? "", where(it.country)].filter((x) => x !== ""));
</script>

<div class="side">
  <Cover url={it.cover_url} {name} size={88} />
  <div class="what">
    <small class="from">An album at {source(it.record.source)}</small>
    <b>{name}</b>
    {#if typeof it.artist === "string"}<span>{it.artist}</span>{/if}
    <small class="figures">{facts.join(" · ")}</small>
    {#if typeof it.url === "string"}<small><a href={it.url} target="_blank" rel="noreferrer">See it there</a></small>{/if}
  </div>
</div>

<style>
  .side {
    display: grid;
    grid-template-columns: 88px minmax(0, 1fr);
    gap: 14px;
    align-items: center;
  }
  .what {
    display: grid;
    gap: 2px;
    overflow-wrap: anywhere;
  }
  .from {
    color: var(--ink-soft);
  }
  a {
    text-decoration: underline;
  }
  @media (max-width: 720px) {
    .side {
      grid-template-columns: 64px minmax(0, 1fr);
    }
  }
</style>
