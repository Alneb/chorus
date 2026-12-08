import { mount } from "svelte";
import App from "./App.svelte";

const target = document.getElementById("app");
if (target === null) {
  throw new Error("chorus: #app element missing from index.html");
}
export default mount(App, { target });
