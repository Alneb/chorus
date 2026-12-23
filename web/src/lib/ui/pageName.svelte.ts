// What the page on screen is called: for the tab, Back's list and a screen reader. Its `h1` says it.
import type { Attachment } from "svelte/attachments";

class PageName {
  /** "" until the page knows it. */
  text = $state("");

  readonly is = (name: string): Attachment => () => {
    this.text = name;
    return () => {
      if (this.text === name) this.text = "";
    };
  };
}

export const pageName = new PageName();
