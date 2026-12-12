// What is being searched for; kept while the user moves between pages.
class Words {
  text = $state("");
  settled = $state("");
  #timer: ReturnType<typeof setTimeout> | undefined;

  type(text: string): void {
    this.text = text;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => {
      this.settled = text.trim();
    }, 220);
  }
}

export const words = new Words();
