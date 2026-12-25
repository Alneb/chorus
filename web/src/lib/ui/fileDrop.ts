// Files from outside let go over the page are music for the library. A place that takes files itself (a picture's)
// has them first; rows dragged within the page are not files.
import { curation } from "../curation.svelte";
import { notices } from "../notices.svelte";
import { router } from "../router.svelte";
import { uploading } from "../uploading.svelte";
import { dropped } from "../uploads";

const hasFiles = (e: DragEvent): boolean => curation.adds && !e.defaultPrevented && e.dataTransfer?.types.includes("Files") === true;

export function filesOver(e: DragEvent): void {
  if (!hasFiles(e)) return;
  e.preventDefault();
  if (e.dataTransfer !== null) e.dataTransfer.dropEffect = "copy";
}

export function filesDropped(e: DragEvent): void {
  if (!hasFiles(e) || e.dataTransfer === null) return;
  e.preventDefault();
  notices.attempt(dropped(e.dataTransfer).then(async (files) => {
    if (await uploading.add(files)) router.go({ page: "downloads" });
  }), "Reading the files…");
}
