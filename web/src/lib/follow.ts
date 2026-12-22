// Work the server does in the background, looked at until it is over. Pure, so `npm test` covers it.

/** Looks that may fail one after the other: the server restarts, or the network is gone for a moment. */
const FAILURES = 30;

/** Call `look` every `every` ms until it says that the work is over, or the page is `gone`. */
export async function untilOver(look: () => Promise<boolean>, gone: () => boolean, every: number): Promise<void> {
  let failed = 0;
  while (!gone()) {
    await new Promise((done) => setTimeout(done, every));
    try {
      if (await look()) return;
      failed = 0;
    } catch (e) {
      failed += 1;
      if (failed === FAILURES) throw e;
    }
  }
}
