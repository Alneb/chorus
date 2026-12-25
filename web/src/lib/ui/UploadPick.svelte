<script lang="ts">
  // The way to choose music on this computer or phone for the library: files, or a folder with all that is in it.
  import { notices } from "../notices.svelte";
  import { router } from "../router.svelte";
  import { uploading } from "../uploading.svelte";
  import { picked } from "../uploads";
  import Icon from "./Icon.svelte";
  const { folder = false, brief = false, label }: { folder?: boolean; /** An icon on a phone. */ brief?: boolean; label: string } = $props();

  function chosen(e: Event & { currentTarget: HTMLInputElement }): void {
    const files = picked(e.currentTarget.files ?? []);
    e.currentTarget.value = "";
    if (files.length === 0) { notices.say("Nothing was chosen."); return; }
    notices.attempt(uploading.add(files).then((any) => { if (any && router.route.page !== "downloads") router.go({ page: "downloads" }); }));
  }
</script>

<label class="quiet small" title={label}><Icon name={folder ? "folder" : "up"} size={18} /><span class:word={brief}>{label}</span><input type="file" aria-label={label} multiple webkitdirectory={folder} onchange={chosen} /></label>

<style>
  label {
    position: relative;
    cursor: pointer;
  }
  input {
    position: absolute;
    inset: 0;
    width: 100%;
    opacity: 0;
    cursor: pointer;
  }
  label:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
