# Research 10: local models for the organiser on the N100 (homeserver)

**Question (owner, 2026-12-09):** can the server, an Intel N100 with 16 GB of RAM, run a local AI for the organiser? Which models should chorus use?

**Method:**
- a web survey by a research agent on 2026-12-09;
- licences, sizes and dates read from Hugging Face and crates.io that day;
- nothing downloaded, nothing run on homeserver;
- assumed budget: about 8 GB free next to the other services.

Speeds marked **M** are measured by someone else on N100/N150 hardware. Speeds marked **E** are estimates: generation ≈ 21.5 GB/s ÷ model file size, capped near 30 t/s, and prompt speed interpolated between the measured points.

## Tasks
1. **Messy filenames → structured fields** (artist, title, version, album, disc, track), in batch, for SORT/Discover.
2. **Judging matches and the learned scorer:**
   - the scorer itself (training on the laptop, inference in Rust);
   - an optional LLM or reranker as an extra signal on borderline pairs.
3. **Embeddings:**
   - text, for names (fuzzy search, grouping);
   - audio, for M9 radio.

## 1. Hardware
- **The N100 has one memory channel:** DDR4-3200 (25.6 GB/s) or DDR5-4800 (38.4 GB/s), per [Intel ARK](https://www.intel.com/content/www/us/en/products/sku/231803/intel-processor-n100/specifications.html). llama.cpp effectively gets about **21–22 GB/s**, derived from the measured speeds below.
- **Instruction sets:** AVX2, no AVX-512. `avx_vnni` appears in one user's `/proc/cpuinfo` dump.
- **Real N100 llama.cpp numbers** (CPU, 4 threads; [ntaka1970, 2026-07-11](https://ntaka1970.hatenablog.com/entry/2026/07/11/110136)):

| Model | Prompt (pp512) | Generation (tg128) |
|---|---|---|
| LFM2.5-1.2B Q6_K (0.92 GiB) | **M 33.7** t/s | **M 23.0** t/s |
| Gemma 3 4B IQ4_NL (2.2 GiB) | **M 23.8** t/s | **M 8.8** t/s |

- **Close relatives:**
  - N150 running Llama 3.2 3B in Ollama: **9.06** t/s generation ([geerlingguy/ai-benchmarks](https://github.com/geerlingguy/ai-benchmarks)).
  - N150 with Vulkan on the iGPU ([Home Assistant forum](https://community.home-assistant.io/t/running-a-local-llm-on-an-intel-n150-mini-pc-for-home-assistant-a-practical-journey/1007724)): Qwen3-4B generates 4.7 t/s, slower than the CPU.
- **Leave the iGPU alone.** It has 24 EUs and Jellyfin already uses it for QSV transcoding. In the one controlled test on a similar Intel iGPU ([jsapede/llama-intel-igpu-bench](https://github.com/jsapede/llama-intel-igpu-bench)), the CPU generated 25 t/s, OpenVINO 12.5 and Vulkan 8.9; only OpenVINO's prompt speed was higher. **Run on the CPU only.**

## 2. LLM candidates
Q4_K_M files. "s/file" assumes 150 prompt tokens plus 80 output tokens.

| Model | Params | Licence | File / RAM with 4k context | Prompt t/s | Gen t/s | s/file | 500 files |
|---|---|---|---|---|---|---|---|
| Qwen3.5-0.8B | 0.87 B | Apache-2.0 | 0.50 / ~0.8 GB | E 80–100 | E 28–32 | ~4.5 | ~40 min |
| LFM2.5-1.2B | 1.17 B | LFM Open v1.0 ⚑ | 0.92 / ~1.3 GB | **M 33.7** | **M 23.0** | ~8 | ~65 min |
| LFM3-1.7B | 1.73 B | LFM Open v1.0 ⚑ | 1.02 / ~1.4 GB | E 35–45 | E 18–20 | ~8 | ~65 min |
| **Qwen3.5-2B** | 2.27 B | Apache-2.0 | 1.19 / ~1.6 GB | E 35–50 | E 15–18 | ~9 | ~75 min |
| Granite 4.0 1B | 1.6 B | Apache-2.0 | ~1.0 GB | E 40 | E 18 | ~8 | ~65 min |
| Gemma 4 E2B | 2 B effective / 5.1 B stored | Apache-2.0 | 2.89 / ~3.3 GB | E 30 | E 10–12 | ~12 | ~1.7 h |
| SmolLM3-3B | 3.1 B | Apache-2.0 | ~1.9 GB | E 26 | E 11 | ~13 | ~1.8 h |
| Llama 3.2 3B | 3.2 B | Llama community (gated) | ~2.0 GB | E 25 | **M 9.06** (N150) | ~15 | ~2 h |
| Ministral 3 3B | 3.8 B | Apache-2.0 | ~2.3 GB | E 22 | E 9 | ~16 | ~2.2 h |
| Phi-4-mini | 3.8 B | MIT | ~2.5 GB | E 22 | E 8.5 | ~16 | ~2.3 h |
| Gemma 3 4B | 3.9 B | Gemma ToU | 2.2 GiB | **M 23.8** | **M 8.8** | ~15 | ~2.1 h |
| **Qwen3.5-4B** | 4.66 B | Apache-2.0 | 2.55 / ~3.2 GB | E 20 | E 8 | ~17.5 | ~2.4 h |
| Gemma 4 E4B | 4 B effective / 8 B stored | Apache-2.0 | ~5 GB | M 20–23 (N150 Vulkan) | M 3.9–4.6 | ~25 | ~3.5 h |

- ⚑ **LFM Open v1.0:** commercial use is licensed only for entities under US$10 M revenue. Personal self-hosting is fine, but it isn't OSI-open, so never bundle it.
- **Nothing above about 4 B parameters is sensible on this box.**
- **Watch:** small Qwen4 models are promised (only a 35B-A3B MoE is out); Ai2 Olmicro has base models only.
- **Quality evidence is thin:**
  - Qwen3.5-2B scores IFEval 61.2 without thinking and 78.6 with it, and covers 201 languages.
  - LFM3-1.7B scores IFStruct 93.7 and is aimed at structured output.
  - No benchmark covers this exact task, so **a 30-file test on the owner's SORT folders decides.**
- **Making it faster:**
  - non-thinking mode and short JSON keys;
  - a fixed instructions + few-shot prefix, which llama.cpp caches;
  - `-np 2..4` parallel slots (estimated 1.5–2× aggregate);
  - run while Jellyfin is idle.

**Runtimes:**
- **llama.cpp `llama-server`** (MIT) is the choice: grammar- or JSON-schema-constrained output, so the result always parses. It runs as a separate systemd service on localhost, started on demand so it doesn't hold RAM all day.
- **Ollama:** the same engine, easier but less control.
- **OpenVINO:** only for the unproven gain in prompt speed on the iGPU.
- **Not inside chorusd:** `llama-cpp-2`, `mistralrs` and `candle` exist, but in-process means 1–3 GB more RSS, a C++ build in the binary, and a crash taking the server down. Instead, an `Organiser` adapter trait over HTTP, which can also point at the laptop.

## 3. A non-LLM tagger for task 1 (recommended as the primary)
- **Prior art:**
  - beets `fromfilename` (regex templates) and Picard's "tags from file names" (both from memory);
  - music NER research: [MusicUGC-NER, COLING 2025](https://aclanthology.org/2025.coling-main.658.pdf), [NLP4MusA 2024](https://aclanthology.org/2024.nlp4musa-1.7.pdf), Deezer's noisy-query NER (EACL 2023), [ISMIR 2001 filename parsing](https://archives.ismir.net/ismir2001/paper/000015.pdf).
  - **No published filename-parsing model or dataset was found.**
- **Plan:**
  - Synthetic training data from the MusicBrainz dump (already planned for the laptop): render recordings into filename templates with noise, e.g. `02. {artist} - {title} ({version}).flac`, `[320]`, scene tags, lowercase short forms like "kgatlw", aliases, Japanese and Cyrillic. The labels come for free.
  - Fine-tune a small multilingual encoder for BIO tagging: artist / title / version / album / disc / track / junk. Candidates: `jhu-clsp/mmBERT-small` (MIT), `distilbert-base-multilingual-cased` (Apache, 135 M), `xlm-roberta-base` (MIT, 279 M).
  - Export to ONNX and run it **inside chorusd with `ort`**.
  - Estimated 2–20 ms per filename: about 1000× faster than an LLM, deterministic, with a calibrated confidence per span.
  - Then: an alias-index check, then the review inbox.
  - Optionally, the LLM labels the owner's real messy names offline as extra training data.

## 4. The scorer and the judge (task 2)

| Option | Version | Licence | Verdict |
|---|---|---|---|
| **Hand-coded logistic regression, coefficients in JSON** | — | — | **Default.** No dependencies, easy to inspect and calibrate (Platt/isotonic), which serves the owner's "accurate certainty" condition |
| LightGBM (Python, laptop) → ONNX → `ort` | ort 2.0.0-rc.15 | MIT/Apache + ONNX Runtime | Path for boosted trees; shares `ort` with the tagger and fastembed |
| `tract-onnx` (pure Rust) | 0.23.11 | MIT/Apache | Has tree-ensemble code; support for the opset-5 `TreeEnsemble` op is unverified |
| `lightgbm3` | 1.0.11 | MIT | C++ bindings; heavy cmake build |
| `perpetual` | 3.0.0-rc.2 | Apache | Pure-Rust gradient boosting; still a release candidate |
| `linfa` / `smartcore` | 0.9.0 / 0.8.0 | MIT/Apache, Apache | Logistic regression (and a forest); no boosted trees |
| `forust-ml` | 0.8.1 | non-standard ⚑ | Avoid until the licence is checked |
| `xgboost` crate | 0.1.4 (2019) | MIT | Dead |

- **An LLM as judge:** about 6–10 s per pair with a 2B model (estimate). Use it only on borderline pairs, and only as an extra *feature* (calibrated log-probability of "same"), never as the decider.
- **A cheaper judge:** the cross-encoder `bge-reranker-v2-m3` (Apache, 568 M, in fastembed). Avoid `jina-reranker-v2-base-multilingual`: CC-BY-NC ⚑.

## 5. Embeddings
- **Text:** `fastembed` 7.8.2 (Apache, on `ort`).
  - **multilingual-e5-small** (MIT, 118 M): recommended, about 10 ms per name (estimate).
  - `paraphrase-multilingual-MiniLM-L12-v2` (Apache): fallback.
  - `Qwen3-Embedding-0.6B` (Apache): better, about 5× slower.
  - `bge-m3` (MIT).
  - Avoid `EmbeddingGemma-300m`: Gemma licence, gated ⚑.
  - Character n-gram similarity on `name_key` stays alongside the embeddings.
- **Audio (M9):**
  - **`bliss-audio`** 0.14.0 is GPL-3.0-only: combinable with AGPL-3.0 (GPLv3 §13), noted in CREDITS when used. It is pure DSP.
  - LAION CLAP `larger_clap_music` (Apache) via ONNX: about 1–2 s per track on the N100 (estimate), workable as an overnight batch.
  - Avoid MERT-v1-95M (CC-BY-NC) ⚑ and MS-CLAP (MS-PL, not GPL-compatible) ⚑.

## 6. Recommendation

| Task | Primary | Fallback |
|---|---|---|
| 1. Messy filenames | Rules → the mmBERT-small tagger (ONNX in chorusd) → alias-index check → review | **Qwen3.5-2B Q4_K_M** in `llama-server` with a JSON schema, only for low-confidence files; Qwen3.5-4B if quality is lacking |
| 2. Scorer | Logistic regression trained on the laptop, coefficients in JSON, calibrated | LightGBM → ONNX → `ort`; LLM or `bge-reranker-v2-m3` only as an extra feature on borderline pairs |
| 3. Text embeddings | multilingual-e5-small via fastembed | Qwen3-Embedding-0.6B |
| 3. Audio embeddings | bliss-audio | LAION CLAP via ONNX, in batch |

**Memory:** the recommended set uses about 2.2 GB (Qwen3.5-2B with context ~1.6 GB, the tagger ~0.3 GB, e5-small ~0.25 GB), well inside 8 GB. **Answer to the owner: yes, the N100 can run it.** A 1–2 B model parses about 500 messy files in about an hour (estimate). The first pass is the tiny tagger, which takes milliseconds per file.

## 7. Unverified, and how to settle it
- **Speeds:** no N100 measurements exist for Qwen3.5, LFM3, Granite, SmolLM3, Ministral or Phi-4-mini. Qwen3.5's hybrid Gated-DeltaNet layers may behave differently on a CPU.
- **homeserver:** its RAM type (DDR4 or DDR5) and `avx_vnni`. Settle with `grep avx_vnni /proc/cpuinfo` and `dmidecode -t memory` on homeserver.
- **Other unknowns:**
  - OpenVINO/SYCL numbers on the N100's iGPU;
  - quality on Spanish, Japanese and Cyrillic filenames;
  - tract's `TreeEnsemble` support;
  - bliss and CLAP timings on the N100;
  - forust-ml's licence.
- **Settling it:** in M5, with the owner's yes, run a one-hour `llama-bench` on homeserver (Qwen3.5-0.8B/2B/4B and LFM3-1.7B; prompt 150, generation 64, `-t 4`) and a 30-file quality test on SORT. That turns the E rows into M rows.

_Written in [session-005](../memory/sessions/session-005-2026-12-09.md) — 2026-12-09._
