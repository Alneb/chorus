# syntax=docker/dockerfile:1
# chorusd, the chorus server, as a container image (docs/DEPLOY.md).
#
#   docker build -t chorus .
#   docker run -p 4533:4533 -v chorus-data:/data -v /path/to/music:/music:ro chorus
#
# The music can be mounted read-only: chorus never writes to it, except playlist files when a
# playlist folder lies inside it (set `playlist_dir` to a writable folder, e.g. under /data).

FROM rust:1-bookworm AS build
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

# uv builds the extractor's environments (here the baseline; at run time the updater's).
FROM ghcr.io/astral-sh/uv:0.13.7 AS uv

FROM debian:bookworm-slim
# python3: the extractor sidecar (docs/design/DISCOVERY.md §2); bubblewrap: its sandbox.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg ca-certificates tini python3 bubblewrap \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data chorus \
 && mkdir -p /data /music \
 && chown chorus /data
COPY --from=uv /uv /usr/local/bin/uv
# QuickJS (quickjs-ng): the JS engine yt-dlp solves YouTube's challenges with (owner, 2026-12-11);
# a static binary, checked against the release's published digest. deno stays the fallback where
# qjs is missing (CHORUS_EXTRACT_JS=quickjs,deno).
ARG QJS_VERSION=v0.18.0
ARG QJS_SHA256=85ded23b9fabe8c1644fc40a8d2bbdd71157affcbd807359c618cc717ee24d7d
ADD --chmod=755 --checksum=sha256:${QJS_SHA256} \
    https://github.com/quickjs-ng/quickjs/releases/download/${QJS_VERSION}/qjs-linux-x86_64 /usr/local/bin/qjs
# The extractor: its code, and the baseline environment the updater falls back to (read-only; the
# updater's own environments live under /data/extract). Installed from the hash-pinned lock.
COPY extract/src /usr/share/chorus/extract/src
COPY extract/pyproject.toml extract/uv.lock /tmp/extract/
RUN cd /tmp/extract \
 && uv export --frozen --no-dev --no-emit-project -o requirements.txt \
 && uv venv --python /usr/bin/python3 /usr/lib/chorus/extract/env \
 && VIRTUAL_ENV=/usr/lib/chorus/extract/env uv pip install --no-cache --require-hashes -r requirements.txt \
 && rm -rf /tmp/extract
COPY --from=build /usr/local/bin/chorusd /usr/local/bin/chorusd
USER chorus
ENV CHORUS_DB=/data/chorus.db \
    CHORUS_LIBRARY=/music \
    CHORUS_LISTEN=0.0.0.0:4533 \
    CHORUS_EXTRACT_ENV=/usr/lib/chorus/extract/env \
    CHORUS_EXTRACT_SOURCE=/usr/share/chorus/extract/src
VOLUME ["/data"]
EXPOSE 4533
ENTRYPOINT ["/usr/bin/tini", "--", "chorusd"]
CMD ["serve", "--scan"]
