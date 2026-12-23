// covers.mjs '{"Album": "/path/cover.jpg", …}': the drawings of covers.html as pictures.
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
const { chromium } = createRequire(new URL("../../../web/package.json", import.meta.url))("playwright");
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1000, height: 1000 } });
await page.goto(`file://${fileURLToPath(new URL("covers.html", import.meta.url))}`);
await page.evaluate(() => document.fonts.ready);
for (const [album, path] of Object.entries(JSON.parse(process.argv[2]))) {
  await page.locator(`svg[data-album="${album}"]`).screenshot({ path, type: "jpeg", quality: 88 });
}
await browser.close();
