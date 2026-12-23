# ADR 0004: recordings are separate from their copies, and the quality tier is derived

- **Status:** accepted
- **Context:** library files, cached streams, remote streams and audio CDs all answer one question: where can this recording
  be played from?
- **Decision:** a recording (what the song is) is separate from its copies (where it can be played). A copy has a kind:
  local, cached, remote or CD. No quality tier is stored; when one is needed, it is derived from the copies.
- **Consequences:** discovery, streaming and the library share one model, and improving a song means adding a better copy.
  A stored tier cannot disagree with the files, because there is none. `copy.lossless` and `copy.pick_rank` are columns that
  the database generates.
