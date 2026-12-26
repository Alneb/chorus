// The one open menu: any button can fill it (Shell draws it).
import type { Target } from "../marks.svelte";
import type { IconName } from "./icons";

export interface Item {
  label: string;
  /** A few soft words under it. */
  note?: string;
  icon?: IconName;
  checked?: boolean;
  /** A line above it: a new group starts. */
  split?: boolean;
  /** The name of the group that starts with it, instead of the line. */
  group?: string;
  /** The lines behind this one: they take the menu's place, with a way back. */
  opens?: Item[];
  /** One of the usual ones: an icon in the row on top. */
  quick?: boolean;
  /** Five stars for this in place of a line; the menu stays open. */
  stars?: Target;
  act: () => void;
}

/** What a menu is about, over its lines. */
export interface About {
  name: string;
  under?: string;
  cover?: string | null;
}

/** Where a menu opens and the element the keyboard returns to. */
export interface Place {
  at: DOMRect;
  from: HTMLElement | undefined;
}

class Menu {
  items: Item[] = $state.raw([]);
  /** "Signal Fires", "Play on". */
  about: About = $state.raw({ name: "" });
  /** The line whose own lines are shown now. */
  inside: Item | undefined = $state.raw();
  /** Where it opens: at the pointer, or under its button. */
  at = $state.raw(new DOMRect());
  #from: HTMLElement | undefined;

  /**
   * Where the event says to open, read at once (after an `await` the event has no element any more).
   * The menu key and Shift+F10 give a right click at 0,0: those open at the element instead.
   */
  place(e: MouseEvent): Place {
    e.preventDefault();
    e.stopPropagation();
    const el = e.currentTarget instanceof HTMLElement ? e.currentTarget : undefined;
    // A menu that leads to another one: the event is over, and the second opens where the first was.
    if (el === undefined) return { at: this.at, from: this.#from };
    const pointer = e.type === "contextmenu" && (e.clientX !== 0 || e.clientY !== 0);
    // A card or a row can't have the focus itself: it goes back to the link in it.
    const on = document.activeElement;
    return { at: pointer ? new DOMRect(e.clientX, e.clientY) : el.getBoundingClientRect(), from: on instanceof HTMLElement && el.contains(on) ? on : el };
  }

  show(where: Place, items: Item[], about: About | string = ""): void {
    this.about = typeof about === "string" ? { name: about } : about;
    this.inside = undefined;
    this.at = where.at;
    this.#from = where.from;
    this.items = items;
  }

  open(e: MouseEvent, items: Item[], about: About | string = ""): void {
    this.show(this.place(e), items, about);
  }

  close(): void {
    this.items = [];
  }

  /** The keyboard goes back to the button the menu came from. */
  refocus(): void {
    this.#from?.focus({ preventScroll: true });
  }
}

export const menu = new Menu();
