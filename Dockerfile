# syntax=docker/dockerfile:1
# chorusd, the chorus server, as a container image (docs/DEPLOY.md).
#
#   docker build -t chorus .
#   docker run -p 4533:4533 -v chorus-data:/data -v /path/to/music:/music:ro chorus
#
# The music can be mounted read-only: chorus never writes to it, except playlist files when a
# playlist folder lies inside it (set `playlist_dir` to a writable folder, e.g. under /data).

FROM rust:1-trixie AS build
# Link-time optimisation: CI passes thin/16 for a push to main (faster) and Cargo.toml's fat/1 for a
# release tag (.github/workflows/image.yml).
ARG LTO=fat
ARG CODEGEN_UNITS=1
# The CPU baseline: x86-64-v3 (AVX2: Intel since Haswell, AMD since Excavator, the N100). The image
# does not start on older CPUs; build with `--build-arg TARGET_CPU=x86-64` for those.
ARG TARGET_CPU=x86-64-v3
WORKDIR /src
COPY . .
# Builds against the committed sqlx offline data (.sqlx/, SQLX_OFFLINE in .cargo/config.toml).
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    CARGO_PROFILE_RELEASE_LTO=$LTO CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$CODEGEN_UNITS \
    RUSTFLAGS="-C target-cpu=$TARGET_CPU" \
    cargo build --release --locked -p chorus-server \
 && cp target/release/chorusd /usr/local/bin/chorusd \
 && strip /usr/local/bin/chorusd

# The web UI: static files, the same on every platform.
FROM node:24-trixie-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# uv builds the extractor's environments (here the baseline; at run time the updater's).
FROM ghcr.io/astral-sh/uv:0.13.7 AS uv

# deno, unpacked from its release zip (checked against the release's published digest).
FROM debian:trixie-slim AS deno
ARG DENO_VERSION=v2.9.9
ARG DENO_SHA256=96d071a7efe3104f3aab665ea4cfd7be8268a9b0e1ecdb4648b0108da91dd909
ADD --checksum=sha256:${DENO_SHA256} \
    https://github.com/denoland/deno/releases/download/${DENO_VERSION}/deno-x86_64-unknown-linux-gnu.zip /tmp/deno.zip
RUN apt-get update && apt-get install -y --no-install-recommends unzip \
 && unzip /tmp/deno.zip -d / && chmod 755 /deno

FROM debian:trixie-slim
# python3: the extractor sidecar (docs/design/DISCOVERY.md §2); bubblewrap: its sandbox.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg ca-certificates tini python3 bubblewrap \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data chorus \
 && mkdir -p /data /music \
 && chown chorus /data
COPY --from=uv /uv /usr/local/bin/uv
# The JS engines yt-dlp solves YouTube's challenges with (measured
# 2026-12-11): deno first (p50 2.6 s per resolve), QuickJS-ng as the fallback
# (7.6 s; static, ~2 MB). Both are checked against the digests their releases publish.
ARG QJS_VERSION=v0.18.0
ARG QJS_SHA256=85ded23b9fabe8c1644fc40a8d2bbdd71157affcbd807359c618cc717ee24d7d
ADD --chmod=755 --checksum=sha256:${QJS_SHA256} \
    https://github.com/quickjs-ng/quickjs/releases/download/${QJS_VERSION}/qjs-linux-x86_64 /usr/local/bin/qjs
COPY --from=deno /deno /usr/local/bin/deno
# The extractor: its code, and the baseline environment the updater falls back to (read-only; the
# updater's own environments live under /data/extract). Installed from the hash-pinned lock.
COPY extract/src /usr/share/chorus/extract/src
# Beside src: the updater reads the loose dependency list from here to build newer environments.
COPY extract/requirements-deps.txt /usr/share/chorus/extract/
COPY extract/pyproject.toml extract/uv.lock /tmp/extract/
RUN cd /tmp/extract \
 && uv export --frozen --no-dev --no-emit-project -o requirements.txt \
 && uv venv --python /usr/bin/python3 /usr/lib/chorus/extract/env \
 && VIRTUAL_ENV=/usr/lib/chorus/extract/env uv pip install --no-cache --require-hashes -r requirements.txt \
 && rm -rf /tmp/extract
# What makes the optional data files (docs/design/DATA-FILES.md). Their Python packages come on the first run.
COPY docs/scripts/music-map.py docs/scripts/song-map.py docs/scripts/catalogue-prepare.py /usr/share/chorus/data/
COPY --chmod=755 docs/scripts/chorus-data /usr/local/bin/chorus-data
COPY --from=build /usr/local/bin/chorusd /usr/local/bin/chorusd
COPY --from=web /web/dist /usr/share/chorus/web
USER chorus
ENV CHORUS_DB=/data/chorus.db \
    CHORUS_LIBRARY=/music \
    CHORUS_LISTEN=0.0.0.0:4533 \
    CHORUS_WEB=/usr/share/chorus/web \
    CHORUS_EXTRACT_ENV=/usr/lib/chorus/extract/env \
    CHORUS_EXTRACT_SOURCE=/usr/share/chorus/extract/src
VOLUME ["/data"]
EXPOSE 4533
ENTRYPOINT ["/usr/bin/tini", "--", "chorusd"]
CMD ["serve", "--scan"]
