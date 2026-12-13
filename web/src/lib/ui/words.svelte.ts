// What is being searched for; kept while the user moves between pages, and in the address so a
// reload or a shared link finds the same.
const asked = new URLSearchParams(window.location.search).get("q") ?? "";

class Words {
  text = $state(asked);
  settled = $state(asked.trim());
  #timer: ReturnType<typeof setTimeout> | undefined;

  type(text: string): void {
    this.text = text;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => {
      this.settled = text.trim();
      const at = window.location.pathname;
      if (at !== "/search" && at !== "/discover") return;
      history.replaceState(history.state, "", this.settled === "" ? at : `${at}?q=${encodeURIComponent(this.settled)}`);
    }, 220);
  }
}

export const words = new Words();
