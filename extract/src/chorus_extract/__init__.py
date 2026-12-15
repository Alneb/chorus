"""chorus-extract: the stream-extraction sidecar of chorusd (docs/design/DISCOVERY.md §2, §4).

chorusd starts this as a long-lived child process and talks JSON lines over stdin/stdout, one
request id per line (``protocol``). It holds yt-dlp *as a library* (a persistent ``YoutubeDL`` per
worker thread, built by the one ``options.ydl_options()``) and ``ytmusicapi`` without an account.

Rules it keeps:

* **It never downloads files.** It answers with stream URLs and metadata; chorusd fetches the
  bytes, so every byte of the library and the cache is written by Rust.
* **Warnings are data.** Every yt-dlp WARNING is returned with the answer it belongs to; the Rust
  supervisor classifies them into ``ExtractorHealth``. yt-dlp's measured silent failure (exit 0,
  warnings only; research/13 §4) is the reason.
* **Inputs are typed and validated.** A resolve takes a video id, never an arbitrary URL, so the
  sidecar can't be made to fetch a page of the caller's choosing.
"""

PROTOCOL_VERSION = 2
