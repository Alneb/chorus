import { readdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { promisify } from "node:util";
import { gzip } from "node:zlib";
import { defineConfig, type Plugin } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// The dev server proxies the API to a running chorusd (CHORUS_SERVER, default localhost:4533).
const server = process.env["CHORUS_SERVER"] ?? "http://127.0.0.1:4533";

/** A `.gz` beside every script and stylesheet, for chorusd to send as it is. */
function compressed(): Plugin {
  let out = "";
  return {
    name: "chorus-compressed",
    apply: "build",
    configResolved: (config) => {
      out = resolve(config.root, config.build.outDir, config.build.assetsDir);
    },
    closeBundle: async () => {
      for (const name of (await readdir(out)).filter((n) => /\.(js|css)$/.test(n))) {
        const file = join(out, name);
        await writeFile(`${file}.gz`, await promisify(gzip)(await readFile(file), { level: 9 }));
      }
    },
  };
}

export default defineConfig({
  // Answers kept on a device (src/lib/lasting.ts) are read only by the build that wrote them.
  define: { __BUILD__: JSON.stringify(new Date().toISOString()), __VERSION__: JSON.stringify(process.env["npm_package_version"] ?? "") },
  plugins: [svelte(), compressed()],
  server: { proxy: { "/api": { target: server, ws: true }, "/rest": server, "/stream": server, "/cover": server, "/artist-image": server, "/auth": server } },
});
