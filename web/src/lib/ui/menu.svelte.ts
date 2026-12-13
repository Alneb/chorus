// The one open menu: any button can fill it (Shell draws it).
import type { IconName } from "./icons";

export interface Item {
  label: string;
  icon?: IconName;
  checked?: boolean;
  act: () => void;
}

class Menu {
  items: Item[] = $state.raw([]);
  /** Where it opens: at the pointer, or under its button. */
  at = $state.raw(new DOMRect());
  #from: HTMLElement | undefined;

  open(e: MouseEvent, items: Item[]): void {
    e.preventDefault();
    e.stopPropagation();
    this.items = items;
    // A menu that leads to another one: the event is over, and the second opens where the first was.
    if (!(e.currentTarget instanceof HTMLElement)) return;
    this.#from = e.currentTarget;
    this.at = e.type === "contextmenu" ? new DOMRect(e.clientX, e.clientY) : e.currentTarget.getBoundingClientRect();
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
