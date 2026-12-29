#
# Clipkit server image: the Rust server, plus every program it runs (ffmpeg, whisper.cpp, yt-dlp, Node for the captions).
#
#   docker build -f docker/Dockerfile -t clipkit .
#   docker run -p 47820:47820 -v clipkit-data:/data clipkit
#
# The server is `clipkit-server` (crates/server); PACKAGE / BIN pick another crate to build, which is how the engine alone is tried before the server exists:
#   docker build -f docker/Dockerfile --build-arg PACKAGE=clipkit-engine --build-arg BIN=clipkit -t clipkit-engine .
#
# Everything that follows the person (settings, videos, models, keys) is in /data (CLIPKIT_DATA_DIR). Keys are given as environment variables
# (CLIPKIT_ANTHROPIC_API_KEY, CLIPKIT_DEEPGRAM_API_KEY, CLIPKIT_SECRET_<ACCOUNT>, see docs/portability.md) or saved in the app, where they
# are kept encrypted in /data/secrets.enc (set CLIPKIT_SECRETS_PASSPHRASE so that the volume alone is not enough to read them).

# ---- speech to text: whisper.cpp, built for the CPU (not for the build machine's own: the image runs on others; x86 needs AVX2, which every server since 2013 has) --------------------------------------------------------------------------------
FROM debian:bookworm-slim AS whisper
ARG WHISPER_VERSION=1.9.5
ARG WHISPER_SHA256=ff1a9053feb509ff9d7729703355541ae9690073a6b1c40eb692c962e0dc1720
RUN apt-get update && apt-get install -y --no-install-recommends build-essential cmake ca-certificates \
 && rm -rf /var/lib/apt/lists/*
RUN apt-get update && apt-get install -y --no-install-recommends curl && rm -rf /var/lib/apt/lists/* \
 && curl -fsSL -o /whisper.tar.gz "https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v${WHISPER_VERSION}.tar.gz" \
 && echo "${WHISPER_SHA256}  /whisper.tar.gz" | sha256sum -c - \
 && mkdir /whisper && tar -xzf /whisper.tar.gz -C /whisper --strip-components=1 \
 && cd /whisper \
 && flags="-DGGML_NATIVE=OFF" \
 && if [ "$(uname -m)" = x86_64 ]; then flags="$flags -DGGML_AVX2=ON -DGGML_FMA=ON -DGGML_F16C=ON"; fi \
 && cmake -B build -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF $flags \
 && cmake --build build --config Release -j"$(nproc)" --target whisper-cli \
 && install -D build/bin/whisper-cli /out/whisper-cli

# ---- the caption drawing program (esbuild bundle of packages/captions) ------------------------------------------------------------------
FROM node:22-bookworm-slim AS captions
WORKDIR /pack/packages/captions
COPY packages/captions/package.json packages/captions/package-lock.json ./
RUN npm ci
COPY packages/captions/ ./
RUN npx --yes esbuild@0.25 src/cli.ts --bundle --platform=node --format=esm --target=node22 --external:@napi-rs/canvas --log-level=warning --outfile=/captions/src/cli.mjs \
 && cp -r fonts styles stickers /captions/ \
 && mkdir -p /captions/node_modules/@napi-rs \
 && cp -r node_modules/@napi-rs/canvas* /captions/node_modules/@napi-rs/

# ---- the web app's screens (apps/web built for the browser; they read the caption package's fonts, styles and stickers) -------------
FROM node:22-bookworm-slim AS web
WORKDIR /pack/apps/web
COPY apps/web/package.json apps/web/package-lock.json ./
RUN npm ci
COPY packages/captions/ /pack/packages/captions/
# The screens read three of the engine's data files (the same ones the engine runs on) at build time.
COPY app.json /pack/app.json
COPY crates/engine/src/export/settings.json /pack/crates/engine/src/export/settings.json
COPY crates/engine/src/recipes/openings.json /pack/crates/engine/src/recipes/openings.json
COPY crates/engine/src/studio/catalog.json /pack/crates/engine/src/studio/catalog.json
COPY apps/web/ ./
RUN npm run build:web

# ---- the Rust program -------------------------------------------------------------------------------------------------------------
FROM rust:1-bookworm AS server
ARG PACKAGE=clipkit-server
ARG BIN=clipkit-server
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p "$PACKAGE" --bin "$BIN" \
 && install -D "target/release/$BIN" /out/clipkit-server

# ---- what runs ---------------------------------------------------------------------------------------------------------------------
# Debian 13 (trixie), not 12: its ffmpeg is 7.1. The 5.1 of Debian 12 has not the audio filters the mix uses (15 of the engine's sound tests fail with it).
FROM node:22-trixie-slim
ARG YTDLP_VERSION=2026.10.26
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg procps ca-certificates curl unzip tini \
 && rm -rf /var/lib/apt/lists/*

# The programs Clipkit finds in CLIPKIT_RESOURCES/tools (see crates/engine/src/tools.rs): the system's ffmpeg and ffprobe, Node, whisper.cpp,
# and yt-dlp as the release's "onedir" folder (the engine keeps its own copy of it in /data and refreshes that daily).
RUN mkdir -p /opt/clipkit/tools \
 && ln -s "$(command -v ffmpeg)" /opt/clipkit/tools/ffmpeg \
 && ln -s "$(command -v ffprobe)" /opt/clipkit/tools/ffprobe \
 && ln -s "$(command -v node)" /opt/clipkit/tools/node \
 && case "$(uname -m)" in aarch64|arm64) asset=yt-dlp_linux_aarch64;; *) asset=yt-dlp_linux;; esac \
 && base="https://github.com/yt-dlp/yt-dlp/releases/download/${YTDLP_VERSION}" \
 && curl -fsSL -o "/tmp/$asset.zip" "$base/$asset.zip" \
 && curl -fsSL "$base/SHA2-256SUMS" | grep " $asset.zip\$" | sed "s# $asset.zip# /tmp/$asset.zip#" | sha256sum -c - \
 && mkdir /opt/clipkit/tools/yt-dlp && unzip -q "/tmp/$asset.zip" -d /opt/clipkit/tools/yt-dlp \
 && mv "/opt/clipkit/tools/yt-dlp/$asset" /opt/clipkit/tools/yt-dlp/yt-dlp && chmod 755 /opt/clipkit/tools/yt-dlp/yt-dlp \
 && rm "/tmp/$asset.zip"
COPY --from=whisper /out/whisper-cli /opt/clipkit/tools/whisper-cli
COPY --from=captions /captions /opt/clipkit/captions
COPY crates/engine/notices/THIRD_PARTY_NOTICES.txt /opt/clipkit/THIRD_PARTY_NOTICES.txt
COPY --from=server /out/clipkit-server /usr/local/bin/clipkit-server
COPY --from=web /pack/apps/web/dist-web /opt/clipkit/ui
COPY docker/entrypoint.sh /usr/local/bin/clipkit-entrypoint

RUN useradd --system --uid 10001 --create-home --home-dir /home/clipkit clipkit \
 && mkdir /data && chown clipkit /data
USER clipkit

ENV CLIPKIT_DATA_DIR=/data \
    CLIPKIT_RESOURCES=/opt/clipkit \
    CLIPKIT_VISION=onnx \
    CLIPKIT_UI=/opt/clipkit/ui \
    CLIPKIT_HOST=0.0.0.0 \
    CLIPKIT_PORT=47820
VOLUME /data
EXPOSE 47820
ENTRYPOINT ["tini", "--", "clipkit-entrypoint"]
CMD ["clipkit-server"]
