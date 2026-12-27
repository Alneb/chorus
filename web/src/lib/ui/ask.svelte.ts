// One small dialog for the two things a page has to ask: a name, or "are you sure?" (AskHost draws it).
interface Question {
  title: string;
  text?: string;
  /** The button that goes ahead. */
  action: string;
  /** A name to type, starting as this; without it, only yes or no. */
  name?: string;
  /** What is typed, when that isn't a name. */
  what?: string;
  /** It takes more than a line. */
  long?: boolean;
}

class Ask {
  question: Question | undefined = $state.raw();
  #answer: ((name: string | undefined) => void) | undefined;

  /** The name typed, or nothing when the user thought better of it. */
  name(question: Question & { name: string }): Promise<string | undefined> {
    return this.#put(question);
  }

  async sure(question: Omit<Question, "name">): Promise<boolean> {
    return (await this.#put(question)) !== undefined;
  }

  #put(question: Question): Promise<string | undefined> {
    this.answer(undefined);
    this.question = question;
    return new Promise((resolve) => {
      this.#answer = resolve;
    });
  }

  answer(name: string | undefined): void {
    this.question = undefined;
    this.#answer?.(name);
    this.#answer = undefined;
  }
}

export const ask = new Ask();
