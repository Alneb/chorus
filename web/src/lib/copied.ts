// Text to the system's clipboard. A server at home is often opened as http://192.168…, where the browser
// has no `navigator.clipboard`: the old way still works there.

export async function copyText(text: string): Promise<void> {
  if ("clipboard" in navigator) {
    await navigator.clipboard.writeText(text);
    return;
  }
  const box = document.createElement("textarea");
  box.value = text;
  box.readOnly = true;
  box.style.cssText = "position:fixed;inset:0 auto auto 0;opacity:0";
  // In an open dialog: elsewhere the focus isn't let out of it.
  const was = document.activeElement;
  (was?.closest("[role=dialog],dialog") ?? document.body).append(box);
  box.select();
  // eslint-disable-next-line @typescript-eslint/no-deprecated -- the only way without https
  const done = document.execCommand("copy");
  box.remove();
  if (was instanceof HTMLElement) was.focus();
  if (!done) throw new Error("The browser didn't let chorus copy it.");
}
