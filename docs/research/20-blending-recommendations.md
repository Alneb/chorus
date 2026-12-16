# Blending several recommenders: what exists

Asked 2026-12-13 by the owner's decision that "some kind of algorithm" should pick from what every
recommendation service proposes. The design that follows from this is
[REFACTOR-discovery-unified §5a](../history/REFACTOR-discovery-unified.md). Read: abstracts, documentation and
project pages found by search. **No code was read and none is reused**; the methods are a few lines each.

## Fusing ranked lists

| Method | What it does | For chorus |
|---|---|---|
| **Reciprocal rank fusion** ([Cormack, Clarke, Büttcher 2009](https://plg.uwaterloo.ca/~gvcormac/cormacksigir09-rrf.pdf)) | each list gives an item `1 / (k + rank)`; the sums are sorted. The paper found it better than each list alone and than Condorcet fusion | **taken**: needs no comparable scores, which two services never have |
| Weighted RRF ([Elasticsearch](https://www.elastic.co/search-labs/blog/weighted-reciprocal-rank-fusion-rrf)) | one weight per list | taken, with weights held near 1 |
| Convex combination of normalised scores ([Bruch et al. 2022](https://arxiv.org/pdf/2210.11934.pdf)) | `a·x + (1-a)·y` | not now. They find it better than RRF, and that a **tuned** RRF carries over badly to new data. But it needs scores that mean something in every list; ours are counts, shares and playlist positions |
| Condorcet and other voting | pairwise majorities | no: slower, and behind RRF in the paper above |

The second finding sets a rule here: **tune little**. One weight per source, pulled towards 1, checked on
a later stretch of history than the one it was set on.

## Giving every source room, and judging it

- **LB Radio** ([documentation](https://troi.readthedocs.io/en/latest/lb_radio.html)) makes one stream of
  recordings per term and interleaves them; "a term with a weight of 3 will contribute 3 times more
  recordings than a term with weight 1". troi itself is GPL-2.0-only: the idea, never the code.
- **Team-draft multileaving** ([Schuth et al. 2014](https://dare.uva.nl/id/88a18d32-b8c8-4ead-86c4-509a3a14ac64)):
  the rankers pick in turn, as captains pick teams; a click counts for the ranker whose pick it was. Made
  to compare many rankers with little traffic. **Taken in part**: a guaranteed share per source and a
  record of who proposed what. A household is far too little traffic for its statistics, so weights move
  slowly (a Beta posterior per source, DISCOVERY §11), not by significance tests.
- Later papers ([Brost et al. 2016](https://arxiv.org/pdf/1608.00788),
  [Oosterhuis and de Rijke 2017](https://arxiv.org/pdf/1711.09454)) correct biases in multileaving at
  large scale; they don't matter at ours.

## Keeping a list varied
Already decided in DISCOVERY §11: maximal marginal relevance, and caps per artist. Caps alone are enough
while lists are short (the simplest rule that can be explained to a user).

## Not found
Any self-hosted music server that blends several services by rank and shows who proposed what. The ones
surveyed (REFACTOR §6, research/02 and research/13) use one source or add scores up.

_Written after session-017 — 2026-12-13._
