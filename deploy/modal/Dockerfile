# The engine's image on Modal: clipkit-step and every program it runs (ffmpeg, yt-dlp, Node for the captions). No music.
# Built with the repository as its context:
#
#   docker build -f deploy/modal/Dockerfile --platform linux/amd64 -t clipkit-step .
#
# `modal deploy deploy/modal/app.py` builds it on Modal; or push it to a registry and set CLIPKIT_ENGINE_IMAGE.
#
# Everything is pinned (security E6): the base images by digest, Debian by the day of its archive, the Python packages by
# hash (requirements-engine.txt), npm and cargo by their lockfiles. To move a pin, change it here and audit again (README).

# ---- the caption drawing program (as in docker/Dockerfile) -----------------------------------------------------------------
FROM node:22-trixie-slim@sha256:45721e27b64d8e502e2f73c1662ecc4ec1e21da6c750402cbff7b508b4e42298 AS captions
WORKDIR /bundle
COPY deploy/modal/esbuild/package.json deploy/modal/esbuild/package-lock.json ./
RUN npm ci
WORKDIR /pack/packages/captions
COPY packages/captions/package.json packages/captions/package-lock.json ./
RUN npm ci
COPY packages/captions/ ./
RUN /bundle/node_modules/.bin/esbuild src/cli.ts --bundle --platform=node --format=esm --target=node22 --external:@napi-rs/canvas --log-level=warning --outfile=/captions/src/cli.mjs \
 && cp -r fonts styles stickers /captions/ \
 && mkdir -p /captions/node_modules/@napi-rs \
 && cp -r node_modules/@napi-rs/canvas* /captions/node_modules/@napi-rs/

# ---- the Rust program ---------------------------------------------------------------------------------------------------------
# Only what is compiled in is copied: nothing under sounds/music but its two lists, and no one's songs.
FROM rust:1-trixie@sha256:6b610a3d7898d4531aee71ec90b7ac072f128c323e5719af8ff8a97fd1fbe663 AS build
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
FROM python:3.12-slim-trixie@sha256:df5f432ededef71dda688441d1e57f631b2427541ac6cce5cf65da41745d3f76
# The archive as it was that day; its packages are still checked against Debian's signatures.
ARG DEBIAN_SNAPSHOT=20261230T000000Z
RUN printf 'Types: deb\nURIs: http://snapshot.debian.org/archive/%s/%s\nSuites: %s\nComponents: main\nSigned-By: /usr/share/keyrings/debian-archive-keyring.gpg\n\n' \
      debian "$DEBIAN_SNAPSHOT" "trixie trixie-updates" debian-security "$DEBIAN_SNAPSHOT" trixie-security > /etc/apt/sources.list.d/debian.sources \
 && apt-get -o Acquire::Check-Valid-Until=false -o Acquire::Retries=5 update \
 && apt-get -o Acquire::Retries=5 install -y --no-install-recommends ffmpeg ca-certificates \
 && rm -rf /var/lib/apt/lists/*
# yt-dlp (which YouTube makes us move often) and FastAPI (for the `probe` endpoint, which runs on this image).
COPY deploy/modal/requirements-engine.txt /tmp/requirements.txt
RUN pip install --no-cache-dir --require-hashes -r /tmp/requirements.txt && rm /tmp/requirements.txt
# Steps run as this user (runner.py drops to it): what takes one over cannot read the process that holds the secrets.
# No USER line: Modal starts every container as root whatever the image says. And no program keeps a way back up.
RUN groupadd --gid 10001 step && useradd --uid 10001 --gid 10001 --no-create-home step \
 && find / -xdev -perm /6000 -type f -exec chmod a-s {} +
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
    CLIPKIT_STEP_UID=10001 \
    CLIPKIT_SECRET_STORE=env CLIPKIT_MODE=cloud
