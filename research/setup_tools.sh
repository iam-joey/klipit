#!/bin/sh
# Rebuild the research-only tools under ~/clipkit-research/tools (nothing is installed globally):
#   venv (torch, demucs, librosa, opencv), vscan (Apple Vision helper), songrec-lite (SongRec's fingerprinting + a plain HTTP client).
# Research only: Demucs and SongRec are never shipped in the app.
set -e
T="$HOME/clipkit-research/tools"; R="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$T/bin"
export UV_PYTHON_INSTALL_DIR="$T/python" UV_CACHE_DIR="$T/uv-cache"
[ -d "$T/venv" ] || uv venv --python 3.12 "$T/venv"
uv pip install --python "$T/venv/bin/python" torch torchaudio demucs librosa numpy opencv-python-headless pillow soundfile scipy
swiftc -O "$R/swift/vscan.swift" -o "$T/bin/vscan"
[ -d "$T/songrec-src" ] || git clone --depth 1 https://github.com/marin-m/SongRec.git "$T/songrec-src"
rm -rf "$T/songrec-lite/src" "$T/songrec-lite/gettextrs"; mkdir -p "$T/songrec-lite"
cp -R "$R/songrec-lite/." "$T/songrec-lite/"
F="$T/songrec-lite/src/core/fingerprinting"
for f in algorithm hanning signature_format user_agent; do ln -sf "../../../../songrec-src/src/core/fingerprinting/$f.rs" "$F/$f.rs"; done
ln -sf ../../../songrec-src/src/plugins/ffmpeg_wrapper.rs "$T/songrec-lite/src/plugins/ffmpeg_wrapper.rs"
(cd "$T/songrec-lite" && CARGO_HOME="$T/cargo-home" cargo build --release)
