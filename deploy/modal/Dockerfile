# The engine's image on Modal: clipkit-step and every program it runs (ffmpeg, yt-dlp, Node for the captions). No music.
# Built with the repository as its context:
#
#   docker build -f deploy/modal/Dockerfile --platform linux/amd64 -t clipkit-step .
#
# `modal deploy deploy/modal/app.py` builds it on Modal; or push it to a registry and set CLIPKIT_ENGINE_IMAGE.

# ---- the caption drawing program (as in docker/Dockerfile) -----------------------------------------------------------------
FROM node:22-trixie-slim AS captions
WORKDIR /pack/packages/captions
COPY packages/captions/package.json packages/captions/package-lock.json ./
RUN npm ci
COPY packages/captions/ ./
RUN npx --yes esbuild@0.25 src/cli.ts --bundle --platform=node --format=esm --target=node22 --external:@napi-rs/canvas --log-level=warning --outfile=/captions/src/cli.mjs \
 && cp -r fonts styles stickers /captions/ \
 && mkdir -p /captions/node_modules/@napi-rs \
 && cp -r node_modules/@napi-rs/canvas* /captions/node_modules/@napi-rs/

# ---- the Rust program ---------------------------------------------------------------------------------------------------------
# Only what is compiled in is copied: nothing under sounds/music but its two lists, and no one's songs.
FROM rust:1-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock app.json ./
COPY crates crates
COPY models models
COPY sounds/sfx sounds/sfx
COPY sounds/music/songs.json sounds/music/suggested_songs.json sounds/music/
COPY packages/captions/test/fixtures/lead.json packages/captions/test/fixtures/
RUN cargo build --release --locked -p clipkit-step && install -D target/release/clipkit-step /out/clipkit-step

# ---- what runs -----------------------------------------------------------------------------------------------------------------
# Debian 13: its ffmpeg is 7.1 (Debian 12's 5.1 lacks audio filters the mix uses).
FROM python:3.12-slim-trixie
ARG YTDLP_VERSION=2026.10.26
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && pip install --no-cache-dir "yt-dlp[default]==${YTDLP_VERSION}"
COPY --from=captions /usr/local/bin/node /usr/local/bin/node
COPY --from=captions /captions /opt/clipkit/captions
COPY crates/engine/notices/THIRD_PARTY_NOTICES.txt /opt/clipkit/THIRD_PARTY_NOTICES.txt
COPY --from=build /out/clipkit-step /usr/local/bin/clipkit-step

ENV CLIPKIT_RESOURCES=/opt/clipkit \
    CLIPKIT_CAPTIONS=/opt/clipkit/captions \
    CLIPKIT_FFMPEG=/usr/bin/ffmpeg \
    CLIPKIT_FFPROBE=/usr/bin/ffprobe \
    CLIPKIT_NODE=/usr/local/bin/node \
    CLIPKIT_YTDLP=/usr/local/bin/yt-dlp \
    CLIPKIT_VISION=onnx \
    CLIPKIT_SECRET_STORE=env CLIPKIT_MODE=cloud
