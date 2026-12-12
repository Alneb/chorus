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
    const button = e.currentTarget instanceof HTMLElement ? e.currentTarget : undefined;
    this.#from = button;
    const atPointer = e.type === "contextmenu" || button === undefined;
    this.at = atPointer ? new DOMRect(e.clientX, e.clientY) : button.getBoundingClientRect();
    this.items = items;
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
