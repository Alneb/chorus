// Draws what the core measured. Its own timer stops when Android suspends the page: that is
// expected, and what "page asleep" counts.
const { invoke } = window.__TAURI__.core;
const by = (id) => document.getElementById(id);
const time = (ms) => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}`;

async function draw() {
  const r = await invoke("report");
  by("state").textContent = r.error ?? r.state;
  by("play").disabled = !r.state.startsWith("ready");
  const facts = { Sound: r.audio, Song: r.title, "Playing for": time(r.elapsed_ms), "Songs played": r.songs,
    "Sound lost": time(r.lost_ms), "Worst gap": time(r.worst_gap_ms), "Page asleep, longest": time(r.longest_page_silence_ms) };
  by("facts").replaceChildren(...Object.entries(facts).flatMap(([name, value]) => {
    const [dt, dd] = [document.createElement("dt"), document.createElement("dd")];
    [dt.textContent, dd.textContent] = [name, value];
    return [dt, dd];
  }));
}
by("play").addEventListener("click", () => invoke("play"));
draw();
setInterval(draw, 1000);
