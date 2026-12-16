// Songs being dragged, and the places that take them (a playlist in the side bar, the queue). HTML5
// drag events behind this one adapter (docs/REFACTOR-ui-interactions.md §2: svelte-dnd-action fights the
// virtual rows). The songs travel in memory; the browser gets their titles as text for other apps.
import type { Attachment } from "svelte/attachments";
import type { Track } from "../data";
import { count } from "../format";

class Drag {
  tracks: readonly Track[] | undefined = $state.raw();

  start(e: DragEvent, tracks: readonly Track[]): void {
    this.tracks = tracks;
    const t = e.dataTransfer;
    if (t === null) return;
    t.effectAllowed = "copyMove";
    t.setData("text/plain", tracks.map((x) => `${x.title} – ${x.artist}`).join("\n"));
    // The picture under the pointer: how many, not the row.
    if (tracks.length > 1) {
      const tag = document.createElement("div");
      tag.textContent = count(tracks.length, "song");
      tag.className = "drag-tag";
      document.body.append(tag);
      t.setDragImage(tag, 10, 10);
      setTimeout(() => { tag.remove(); });
    }
  }

  end = (): void => {
    this.tracks = undefined;
  };
}

export const drag = new Drag();

/**
 * Lets songs be dropped on the element: it gets `data-drop` while they are over it.
 * `accepts` false (a list one may not change) turns it off.
 */
export function songDrop(take: (tracks: readonly Track[]) => void, accepts = true): Attachment<HTMLElement> {
  return (el) => {
    if (!accepts) return;
    let depth = 0;
    // Let go anywhere, also on something inside that took the songs itself.
    $effect(() => {
      if (drag.tracks !== undefined) return;
      depth = 0;
      delete el.dataset["drop"];
    });
    const over = (e: DragEvent): void => {
      if (drag.tracks === undefined) return;
      e.preventDefault();
      if (e.dataTransfer !== null) e.dataTransfer.dropEffect = "copy";
    };
    const enter = (e: DragEvent): void => {
      if (drag.tracks === undefined) return;
      over(e);
      depth++;
      el.dataset["drop"] = "";
    };
    const leave = (): void => {
      depth = Math.max(0, depth - 1);
      if (depth === 0) delete el.dataset["drop"];
    };
    const dropped = (e: DragEvent): void => {
      const tracks = drag.tracks;
      depth = 0;
      delete el.dataset["drop"];
      if (tracks === undefined) return;
      e.preventDefault();
      e.stopPropagation();
      drag.end();
      take(tracks);
    };
    el.addEventListener("dragenter", enter);
    el.addEventListener("dragover", over);
    el.addEventListener("dragleave", leave);
    el.addEventListener("drop", dropped);
    return () => {
      el.removeEventListener("dragenter", enter);
      el.removeEventListener("dragover", over);
      el.removeEventListener("dragleave", leave);
      el.removeEventListener("drop", dropped);
    };
  };
}
