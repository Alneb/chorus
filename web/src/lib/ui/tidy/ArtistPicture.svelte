<script lang="ts">
  // An artist's picture: which one is shown, one of your own in its place, and back [G-335].
  import { api, type Schemas } from "../../api/client";
  import { artistInfo, must } from "../../data";
  import { source } from "../../format";
  import { notices } from "../../notices.svelte";
  import Cover from "../Cover.svelte";
  import Load from "../Load.svelte";
  const { id, name, done }: { id: Schemas["ArtistUid"]; name: string; done: () => void } = $props();

  const LARGEST = 20 * 1024 * 1024;
  let sending = $state(false);

  async function send(file: File | undefined): Promise<void> {
    if (file === undefined) return;
    if (file.size > LARGEST) {
      notices.say("A picture may have 20 MB at most.");
      return;
    }
    sending = true;
    try {
      must(await api.PUT("/api/library/artists/{id}/picture", {
        params: { path: { id } }, body: "", bodySerializer: () => file, headers: { "Content-Type": "application/octet-stream" },
      }));
      notices.say("Saved");
      done();
    } finally {
      sending = false;
    }
  }

  async function back(): Promise<void> {
    must(await api.DELETE("/api/library/artists/{id}/picture", { params: { path: { id } } }));
    done();
  }

  /** Where the one that is shown comes from. */
  function told(p: Schemas["PictureDto"] | null | undefined): string {
    if (p === null || p === undefined) return "There is no picture yet.";
    if (p.source === "user") return "You chose this one.";
    return p.source === "sidecar" ? "From the artist’s folder." : `From ${source(p.source)}.`;
  }
</script>

<Load load={() => artistInfo(id)}>
  {#snippet children(info)}
    <div class="picture">
      <Cover url={info.picture?.url} {name} size={96} round />
      <div class="said">
        <p>{told(info.picture)}</p>
        <label class="quiet pick">{sending ? "Sending…" : "Choose a picture"}<input type="file" accept="image/jpeg,image/png,image/webp" disabled={sending} onchange={(e) => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; notices.attempt(send(file)); }} /></label>
        {#if info.picture?.source === "user"}<button type="button" class="quiet" onclick={() => { notices.attempt(back()); }}>Take it back</button>{/if}
        <p class="soft">A file called artist.jpg in the artist’s folder is read by itself, within the hour.</p>
      </div>
    </div>
  {/snippet}
</Load>

<style>
  .picture {
    display: grid;
    grid-template-columns: 96px minmax(0, 1fr);
    gap: 1rem;
    align-items: center;
  }
  .said {
    display: grid;
    gap: 0.6rem;
    justify-items: start;
  }
  .pick {
    position: relative;
    justify-self: start;
    width: fit-content;
    cursor: pointer;
  }
  .pick input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .pick:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .soft {
    color: var(--ink-soft);
  }
</style>
