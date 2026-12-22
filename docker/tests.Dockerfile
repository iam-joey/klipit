# The workspace's tests, on Linux (Debian 13, ffmpeg 7.1), with the same programs as the image: they are taken from it.
#   docker build -f docker/Dockerfile -t clipkit:local .
#   docker build -f docker/tests.Dockerfile -t clipkit-tests .
#   docker run --rm --init -v "$PWD":/src -v clipkit-test-target:/target clipkit-tests
# --init matters: a test that kills a program's child checks that it is gone, and with no init process in the container it stays as a zombie.
# Everything but the Tauri desktop shell (it needs GTK and WebKit; the web app replaces it on Linux).
# The target folder is a volume: remove it (docker volume rm clipkit-test-target) when done, it grows to several GB.
FROM rust:1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg procps ca-certificates curl \
 && rm -rf /var/lib/apt/lists/*
COPY --from=clipkit:local /usr/local/bin/node /usr/local/bin/node
COPY --from=clipkit:local /opt/clipkit/captions /opt/clipkit/captions
COPY --from=clipkit:local /opt/clipkit/tools/whisper-cli /opt/clipkit/tools/whisper-cli
RUN ln -s "$(command -v ffmpeg)" /opt/clipkit/tools/ffmpeg && ln -s "$(command -v ffprobe)" /opt/clipkit/tools/ffprobe \
 && ln -s /usr/local/bin/node /opt/clipkit/tools/node
ENV CLIPKIT_RESOURCES=/opt/clipkit CLIPKIT_VISION=onnx CARGO_TARGET_DIR=/target CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
WORKDIR /src
CMD ["cargo", "test", "--workspace", "--exclude", "clipkit-desktop", "--locked", "--no-fail-fast"]
