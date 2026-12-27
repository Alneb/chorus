import "@fontsource-variable/figtree";
import "@fontsource-variable/hanken-grotesk";
import "./styles/tokens.css";
import "./styles/base.css";
import { mount } from "svelte";
import App from "./App.svelte";
import { inApp } from "./lib/app";
import { watchForMistakes } from "./lib/report";
import Pair from "./Pair.svelte";

const target = document.getElementById("app");
if (target === null) {
  throw new Error("chorus: #app element missing from index.html");
}
// The app pads its own window edges; the page must not pad them again (tokens.css --safe-*).
if (inApp) document.documentElement.dataset["app"] = "";
watchForMistakes();
// The pairing page stands alone: it opens from a device's QR code, without the player.
export default mount(window.location.pathname === "/pair" ? Pair : App, { target });
