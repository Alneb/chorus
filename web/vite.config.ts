import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// The dev server proxies the API to a running chorusd (CHORUS_SERVER, default localhost:4533).
const server = process.env["CHORUS_SERVER"] ?? "http://127.0.0.1:4533";

export default defineConfig({
  plugins: [svelte()],
  server: { proxy: { "/api": { target: server, ws: true }, "/rest": server, "/stream": server, "/cover": server, "/auth": server } },
});
