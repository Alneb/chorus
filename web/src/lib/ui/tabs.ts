import type { Attachment } from "svelte/attachments";

/** Tabs that scroll sideways start with the open one in the middle, not out of sight. */
export const openInSight: Attachment<HTMLElement> = (nav) => {
  const open = nav.querySelector<HTMLElement>("[aria-current]");
  if (open === null) return;
  const [a, b] = [nav.getBoundingClientRect(), open.getBoundingClientRect()];
  nav.scrollLeft += b.left - a.left - (a.width - b.width) / 2;
};
