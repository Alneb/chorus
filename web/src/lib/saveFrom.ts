/** The browser downloads what is at `href` by itself, under the server's name for it or under `name`. */
export function saveFrom(href: string, name = ""): void {
  const link = document.createElement("a");
  link.href = href;
  link.download = name;
  link.click();
}
