# Discovery: speed and search quality (as built)

Session 014, the `discovery` branch, between B1 and B2. The owner asked for a "QUICK" external
program and for search quality above 95 % top-1. The measurements and the reasoning are in
[research/19-stream-speed.md](research/19-stream-speed.md); this file records what was built,
where, and how to run it.

## 1. What changed

| Piece | Where | What it does |
|---|---|---|
| Native search | `chorus-providers/src/stream/innertube.rs` | The YouTube Music search POST (`youtubei/v1/search`, `WEB_REMIX`, the filter params, the `SOCS=CAI` consent cookie), gzip, no redirects; rows parsed by shape; play counts read. `NativeError::{Transport, Shape}`. Fixtures in `tests/data/innertube/`. |
| Native first, sidecar fallback | `stream/ytmusic.rs` | `YtMusic::with_native`: each page asks the native client; any native error is answered by the sidecar for that page, with a warning. |
| URL cache | `stream/resolve_cache.rs`, `stream/guard.rs` | A resolved URL is reused until 10 min before its `expire` (30 min when it has none), 2,048 entries; a per-id lock makes concurrent resolves of one id share a call. In `Guarded`, so every provider has it. |
| DNS cache | `http.rs` (`CachingResolver`) | Lookups reused for 10 min in the native client (a dead first nameserver cost 5 s per lookup). |
| Pre-resolve | `chorus-services/src/discover/search.rs` | After a provider answers, its top song is resolved in the background. |
| Warm-up | `chorus-server/src/discover.rs` | At boot the sidecar starts (imports, handshake, a health ask) and the native client opens its connection. |
| Flags | `chorus-server/src/discover.rs` | `--ytm-native-search` / `CHORUS_YTM_NATIVE_SEARCH` (default on), `--discover-pre-resolve` / `CHORUS_DISCOVER_PRE_RESOLVE` (default on). |
| `plays` | `extract/protocol.rs`, `items.py`, `RemoteHit` | The play count of a row, from both clients. |
| The stream matcher | `chorus-domain/src/stream_match.rs` | `score`/`rank`/`sure` of a provider row against a wanted song; `same_title`, `same_artist`, `upload_names`, `wanted_version`, `text_key`, `credit_parts`. Not wired into search yet (B5). |
| Speed benchmark | `chorus-providers/examples/stream_bench.rs` | Cold and warm, search and resolve, sidecar vs native, burst, cache. |
| Quality eval | `docs/scripts/search-eval-sample.py`, `examples/search_capture.rs`, `examples/search_eval.rs` | Sample the owner's history, capture answers (≤ 2 req/s), score offline. |

## 2. How to run the tools

```text
# speed (talks to YouTube)
cargo run --release -p chorus-providers --example stream_bench -- \
    --env extract/.venv --source extract/src --queries q.txt --ids ids.txt --fresh-cache

# quality: sample, capture (talks to YouTube), score (offline); keep EVAL outside the repo
python3 -I docs/scripts/search-eval-sample.py LISTENS.zip $EVAL/sample-500.jsonl 500 14
cargo run --release -p chorus-providers --example search_capture -- $EVAL/sample-500.jsonl $EVAL/captures
cargo run --release -p chorus-providers --example search_eval -- $EVAL/sample-500.jsonl $EVAL/captures \
    --out $EVAL/results.jsonl
# the songs with no sure row get their videos page:
EVAL_NO_SURE_OUT=$EVAL/no-sure.txt cargo run … --example search_eval -- …
cargo run … --example search_capture -- $EVAL/sample-500.jsonl $EVAL/captures --videos "$(cat $EVAL/no-sure.txt)"
```

## 3. Results in one place

- Search, one songs page: sidecar p50 421 ms, native 390 ms; 8 at once: sidecar 2.7 s, native
  0.96 s; a cold sidecar's first search 1.25–3.3 s, the native client's first 421 ms.
- Resolve: p50 2.6 s (deno), 0 ms from the cache; QuickJS 7.6 s; the Rust wrappers 3.6–4.2 s.
- Quality, 500 songs: top-1 92.2 % (YouTube Music's order 88.4 %), 99.8 % of the songs YouTube
  Music has, 0 confident-wrong; 7.6 % absent.

## 3b. After the owner's feedback (same session)

- `MatchProfile::{Stream, Own}` and `length_tolerance_ms` (max(6 s, 2.5 %) / max(3 s, 1 %));
  `StreamScore::{sure(profile), total_for(profile), length_ok(profile)}`; the raw
  `length_delta_ms`/`wanted_ms` kept on the score.
- `Aliases` (`add`, `of`, `sources`), `AliasSource`, `AliasRelation::{Same, BandMember}`;
  `score_with`, `rank_with`, `same_artist_with`.
- `search_eval --profile stream|own --aliases FILE --labels FILE`, the "sure and right" column,
  per-song `nearest_ms`; `docs/scripts/search-eval-aliases.py` (MBIDs from the history, then
  MusicBrainz aliases and band membership, cached, never caching a failure).
- Tests: `the_length_tolerance_grows_with_the_length_and_streaming_is_looser`,
  `a_different_album_never_vetoes_a_sure_match`, `aliases_from_any_source_combine_into_one_lookup`.

## 3c. The owner's answers (session 016)

- `stream_match` is a module directory: `mod.rs` (scoring), `aliases.rs` (the book and the
  `NameEvidence` port), `pick.rs` (`SongOrigin`, `ArtistBasis`, `Pick`, `ConfirmWhy`, `OwnPermit`,
  `UserConfirmation`, `OwnBasis`), `tests.rs`.
- `StreamScore::pick(profile)`; `sure` = `pick == Take`; `fan_upload: bool` became
  `basis: ArtistBasis`. `Wanted.origin`. `AliasSource::YouTube` removed.
- `chorus_domain::stream_evidence`: `MatchKnowledge`, `Reading`, `StreamObservation`
  (`of_match`, `external_ref`), `ObservedRow`, `Availability`, `EvidenceSink`.
- Title forms without soundtrack wrappers and trailing source groups.
- `search_eval --evidence FILE`; the confirm-first count; labels reach the ranker as
  `SongOrigin::Video`. Numbers: research/19 § session 016.

## 4. Failure modes

- **InnerTube changes shape:** `parse_search` returns `Shape`, the sidecar answers, a warning is
  logged per page. The fixtures test the parser; a live capture against ytmusicapi
  (`search_capture --sidecar N`) checks it agrees (99.9 % of rows on 2026-12-11).
- **A cached URL dies early** (YouTube revokes it): the play fails once; the client's retry
  resolves again only after the entry expires. Not handled yet: B3 drops the entry on a 403.
- **Pre-resolve load:** one extra resolve per search (three YouTube requests and a JS solve);
  off with the flag.
- **Shape rules in the matcher are lenient by design** (long vowels, a leading "The", a lost
  "/"); each is a named function with a test, and a wrong `sure()` would show as confident-wrong
  in the eval (0 today).

## 5. Tests

- `stream::innertube` (fixtures: songs, albums, artists), `stream::resolve_cache`,
  `stream::guard::a_url_is_resolved_once_while_it_is_good`,
  `discover::search::the_top_song_is_pre_resolved_when_asked`, `stream_match` (6 tests over every
  rule above, with the real shapes that motivated them, names changed where private).

_Written in session-014 — 2026-12-11._
_Updated in session-014 — 2026-12-11 (profiles, proportional length, aliases)._
_Updated in session-016 — 2026-12-11 (the owner's answers, the metadata port, wrappers)._
