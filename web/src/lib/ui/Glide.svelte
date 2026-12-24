<script lang="ts">
  // One line of text. When it doesn't fit it glides to its end and back (owner, 2026-12-16), as
  // Spotify's and YouTube Music's player titles do; still, with an ellipsis, for who wants less motion.
  import type { Snippet } from "svelte";
  import type { Attachment } from "svelte/attachments";
  const { children }: { children: Snippet } = $props();
  let long = $state(false);
  /** It rests this long at each end, and goes so many pixels a second. */
  const RESTS = 2000;
  const PACE = 42;
  /** How much of the line fades where the text goes on. */
  const FADE = 22;
  const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  const glide: Attachment<HTMLElement> = (line) => {
    const text = line.firstElementChild;
    if (!(text instanceof HTMLElement)) return;
    let going: Animation | undefined;
    let edges: Animation | undefined;
    let was = 0;
    const seen = new ResizeObserver(() => {
      const over = Math.max(0, Math.ceil(text.offsetWidth - line.clientWidth));
      if (over === was) return;
      was = over;
      going?.cancel();
      edges?.cancel();
      long = over > 2;
      if (!long || still) return;
      const ms = RESTS * 2 + (over / PACE) * 1000;
      const [here, there] = ["translateX(0)", `translateX(${String(-over)}px)`];
      going = text.animate(
        [{ transform: here }, { transform: here, offset: RESTS / ms }, { transform: there, offset: 1 - RESTS / ms }, { transform: there }],
        { duration: ms, iterations: Infinity, direction: "alternate" },
      );
      // Only an end with more behind it fades: neither the first letter at rest nor the last one.
      // Short of the middle, where the two would meet: by a rounding the first could come after the second, which
      // the browser refuses.
      const fades = Math.min(0.49, FADE / over) * (1 - (2 * RESTS) / ms);
      const [off, on] = ["0px", `${String(FADE)}px`];
      edges = line.animate(
        [
          { "--fade-left": off, "--fade-right": on },
          { "--fade-left": off, offset: RESTS / ms },
          { "--fade-left": on, offset: RESTS / ms + fades },
          { "--fade-right": on, offset: 1 - RESTS / ms - fades },
          { "--fade-right": off, offset: 1 - RESTS / ms },
          { "--fade-left": on, "--fade-right": off },
        ],
        { duration: ms, iterations: Infinity, direction: "alternate" },
      );
    });
    seen.observe(line);
    seen.observe(text);
    return () => {
      seen.disconnect();
      going?.cancel();
      edges?.cancel();
    };
  };
</script>

<span class="line cut" class:long={long && !still} class:still {@attach glide}><span>{@render children()}</span></span>

<style>
  /* Room for the letters' tails, which the line's own cut would take. */
  .line {
    padding-bottom: 0.14em;
    margin-bottom: -0.14em;
  }
  .line > span {
    display: inline-block;
    vertical-align: top;
  }
  .still > span {
    display: inline;
  }
  .long {
    text-overflow: clip;
    mask-image: linear-gradient(to right, transparent, #000 var(--fade-left), #000 calc(100% - var(--fade-right)), transparent);
  }
</style>
