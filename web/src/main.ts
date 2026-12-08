import { mount } from "svelte";
import App from "./App.svelte";
import Pair from "./Pair.svelte";

const target = document.getElementById("app");
if (target === null) {
  throw new Error("chorus: #app element missing from index.html");
}
// No router yet (M7): the pairing page is picked by path.
export default mount(window.location.pathname === "/pair" ? Pair : App, { target });
