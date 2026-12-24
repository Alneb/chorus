import "@fontsource-variable/figtree";
import "@fontsource-variable/hanken-grotesk";
import "./styles/tokens.css";
import "./styles/base.css";
import { mount } from "svelte";
import App from "./App.svelte";
import { inApp } from "./lib/app";
import AppPass from "./AppPass.svelte";
import Pair from "./Pair.svelte";

const target = document.getElementById("app");
if (target === null) {
  throw new Error("chorus: #app element missing from index.html");
}
// The app pads its own window edges; the page must not pad them again (tokens.css --safe-*).
if (inApp) document.documentElement.dataset["app"] = "";
// These pages stand alone, without the player: a device or an app opens them.
const alone = { "/pair": Pair, "/app-pass": AppPass }[window.location.pathname];
export default mount(alone ?? App, { target });
