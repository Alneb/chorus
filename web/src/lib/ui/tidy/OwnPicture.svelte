<script lang="ts">
  // The picture of an artist or the cover of an album: which one is shown, one of your own in its place, and back [G-335].
  import { api, type Schemas } from "../../api/client";
  import { artistInfo, group, groupInfo, must } from "../../data";
  import { source } from "../../format";
  import { notices } from "../../notices.svelte";
  import type { Ref } from "../../tidy";
  import Cover from "../Cover.svelte";
  import Load from "../Load.svelte";
  const { of, name, done }: { of: Extract<Ref, { kind: "artist" | "release_group" }>; name: string; done: () => void } = $props();

  const LARGEST = 20 * 1024 * 1024;
  let sending = $state(false);

  interface Shown { url: string | null | undefined; own: boolean; said: string }

  async function shown(): Promise<Shown> {
    if (of.kind === "release_group") {
      const [info, album] = await Promise.all([groupInfo(of.id), group(of.id)]);
      const url = album.group.cover_url;
      const own = info.picture?.source === "user";
      const said = own ? "You chose this one, for every edition." : url === null || url === undefined ? "There is no cover yet." : "From its files, their folder or a source.";
      return { url, own, said };
    }
    const { picture } = await artistInfo(of.id);
    return { url: picture?.url, own: picture?.source === "user", said: told(picture) };
  }

  /** Where an artist's picture comes from. */
  function told(p: Schemas["PictureDto"] | null | undefined): string {
    if (p === null || p === undefined) return "There is no picture yet.";
    if (p.source === "user") return "You chose this one.";
    return p.source === "sidecar" ? "From the artist’s folder." : `From ${source(p.source)}.`;
  }

  async function send(file: File | undefined): Promise<void> {
    if (file === undefined) return;
    if (file.size > LARGEST) {
      notices.say("A picture may have 20 MB at most.");
      return;
    }
    sending = true;
    const as = { body: "", bodySerializer: () => file, headers: { "Content-Type": "application/octet-stream" } };
    try {
      if (of.kind === "artist") must(await api.PUT("/api/library/artists/{id}/picture", { params: { path: { id: of.id } }, ...as }));
      else must(await api.PUT("/api/library/release-groups/{id}/picture", { params: { path: { id: of.id } }, ...as }));
      notices.say("Saved");
      done();
    } finally {
      sending = false;
    }
  }

  async function back(): Promise<void> {
    if (of.kind === "artist") must(await api.DELETE("/api/library/artists/{id}/picture", { params: { path: { id: of.id } } }));
    else must(await api.DELETE("/api/library/release-groups/{id}/picture", { params: { path: { id: of.id } } }));
    done();
  }
</script>

<Load load={shown}>
  {#snippet children(now)}
    <div class="picture">
      <Cover url={now.url} {name} size={96} round={of.kind === "artist"} />
      <div class="said">
        <p>{now.said}</p>
        <label class="quiet pick">{sending ? "Sending…" : "Choose a picture"}<input type="file" accept="image/jpeg,image/png,image/webp" disabled={sending} onchange={(e) => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; notices.attempt(send(file)); }} /></label>
        {#if now.own}<button type="button" class="quiet" onclick={() => { notices.attempt(back()); }}>Take it back</button>{/if}
        <p class="soft">{of.kind === "artist" ? "A file called artist.jpg in the artist’s folder is read by itself, within the hour." : "Your files stay as they are. To put it into those without a picture, tick The album’s cover under Tags in the files."}</p>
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
