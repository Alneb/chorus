import type { Attachment } from "svelte/attachments";

/** Do `act` when the end of a long list comes near, a screen or so before it is reached: the button it is put on
 *  stays for those who press it, or whose reading failed. */
export const near = (act: () => void): Attachment<HTMLElement> => (el) => {
  const seen = new IntersectionObserver(
    (entries) => { if (entries.at(-1)?.isIntersecting === true) act(); },
    { root: el.closest("[data-view]"), rootMargin: "600px" },
  );
  seen.observe(el);
  return () => { seen.disconnect(); };
};
