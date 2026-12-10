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

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg ca-certificates tini \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data chorus \
 && mkdir -p /data /music \
 && chown chorus /data
COPY --from=build /usr/local/bin/chorusd /usr/local/bin/chorusd
USER chorus
ENV CHORUS_DB=/data/chorus.db \
    CHORUS_LIBRARY=/music \
    CHORUS_LISTEN=0.0.0.0:4533
VOLUME ["/data"]
EXPOSE 4533
ENTRYPOINT ["/usr/bin/tini", "--", "chorusd"]
CMD ["serve", "--scan"]
