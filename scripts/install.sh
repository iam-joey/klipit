#!/bin/sh
# Installs and starts Clipkit with Docker. One copy-paste, Mac or Linux:
#
#   curl -fsSL https://PLACEHOLDER-clipkit-install-url/install.sh | sh      (the address is not published yet: from a checkout, run  sh scripts/install.sh )
#
# What it does: checks that Docker is installed and running; makes the folder ~/clipkit (CLIPKIT_DIR) with a compose.yaml and a .env that
# holds a freshly made token; builds and starts Clipkit; prints the link to open (with the token in it). Run it again at any time: it
# keeps the token and the data and only brings Clipkit up to date.
#
# The folder also gets a small `clipkit` command:  clipkit start | stop | update | logs | status | open | link
#   (put it on your PATH:  ln -s ~/clipkit/clipkit ~/.local/bin/clipkit )
#
# Settings (environment variables, all optional):
#   CLIPKIT_DIR     where it lives                         (default ~/clipkit)
#   CLIPKIT_PORT    the port on this computer              (default 47820)
#   CLIPKIT_IMAGE   a published image to pull instead of building the app here, for example ghcr.io/OWNER/clipkit:latest
#                   (PLACEHOLDER: no image is published yet, so by default the app is built on your computer, which takes a while the first time)
#   CLIPKIT_REPO    where the source is fetched from when this script was not run from a checkout (PLACEHOLDER until the project is public)
set -eu

here="$(cd "$(dirname "$0")" 2>/dev/null && pwd || true)"
DIR="${CLIPKIT_DIR:-$HOME/clipkit}"
PORT="${CLIPKIT_PORT:-47820}"
IMAGE="${CLIPKIT_IMAGE:-}"
REPO="${CLIPKIT_REPO:-https://github.com/OWNER/clipkit.git}"

say() { printf '%s\n' "$*"; }
stop_with() { printf '\n%s\n\n' "$*" >&2; exit 1; }

# ---- Docker ------------------------------------------------------------------------------------------------------------------------------
if ! command -v docker >/dev/null 2>&1; then
  case "$(uname -s)" in
    Darwin) where="Install Docker Desktop (or Colima) first: https://www.docker.com/products/docker-desktop/";;
    *) where="Install Docker first: https://docs.docker.com/engine/install/";;
  esac
  stop_with "Clipkit runs inside Docker, and Docker is not installed on this computer.
$where
Then run this again."
fi
if ! docker info >/dev/null 2>&1; then
  stop_with "Docker is installed but not running.
Open Docker Desktop (or start your Docker service), wait until it says it is running, then run this again."
fi
if ! docker compose version >/dev/null 2>&1; then
  stop_with "Docker is running but it has no \"compose\" part.
Update Docker Desktop, or install the Compose plugin: https://docs.docker.com/compose/install/
Then run this again."
fi

# ---- the folder, the token, the compose file ---------------------------------------------------------------------------------------------
mkdir -p "$DIR"
chmod 700 "$DIR"
cd "$DIR"

random() { LC_ALL=C tr -dc 'a-f0-9' </dev/urandom | head -c "$1"; }

if [ ! -f .env ]; then
  umask 077
  {
    echo "# Made by install.sh. The token is the password for your Clipkit link; keep this file private."
    echo "CLIPKIT_TOKEN=$(random 40)"
    echo "# Locks the AI keys you paste into Clipkit, so that the data volume alone cannot read them."
    echo "CLIPKIT_SECRETS_PASSPHRASE=$(random 48)"
    echo "CLIPKIT_PORT=$PORT"
    [ -n "$IMAGE" ] && echo "CLIPKIT_IMAGE=$IMAGE"
  } > .env
  umask 022
fi
# A port or image given now wins over the one saved.
set_var() { # name value
  if grep -q "^$1=" .env; then sed "s|^$1=.*|$1=$2|" .env > .env.new && cat .env.new > .env && rm .env.new; else echo "$1=$2" >> .env; fi
}
[ -n "${CLIPKIT_PORT:-}" ] && set_var CLIPKIT_PORT "$PORT"
[ -n "$IMAGE" ] && set_var CLIPKIT_IMAGE "$IMAGE"

# Where the app is built from, when no published image is used.
if [ -f "$here/../docker/Dockerfile" ]; then
  SRC="$(cd "$here/.." && pwd)"
elif [ -f "$DIR/src/docker/Dockerfile" ]; then
  SRC="$DIR/src"
  [ -z "$IMAGE" ] && command -v git >/dev/null 2>&1 && git -C "$SRC" pull --ff-only >/dev/null 2>&1 || true
else
  [ -n "$IMAGE" ] || {
    command -v git >/dev/null 2>&1 || stop_with "git is needed to fetch Clipkit's source (there is no published image yet). Install git, or run this from a downloaded copy of Clipkit."
    say "Fetching Clipkit's source into $DIR/src ..."
    git clone --depth 1 "$REPO" "$DIR/src" || stop_with "Could not fetch $REPO. (Until the project is public, run this from a checkout: sh scripts/install.sh)"
  }
  SRC="$DIR/src"
fi

cat > compose.yaml <<YAML
# Made by install.sh (it is made again each time it runs: change settings in .env, not here).
services:
  clipkit:
    # PLACEHOLDER image name: nothing is published at ghcr.io/OWNER/clipkit yet. Without CLIPKIT_IMAGE, the app is built from the source below.
    image: \${CLIPKIT_IMAGE:-clipkit:local}
    build:
      context: $SRC
      dockerfile: docker/Dockerfile
    restart: unless-stopped
    ports:
      # Only this computer can reach it. Put an HTTPS reverse proxy in front before opening it to a network.
      - "127.0.0.1:\${CLIPKIT_PORT:-47820}:47820"
    volumes:
      - clipkit-data:/data
    environment:
      CLIPKIT_TOKEN: \${CLIPKIT_TOKEN}
      CLIPKIT_SECRETS_PASSPHRASE: \${CLIPKIT_SECRETS_PASSPHRASE:-}
      CLIPKIT_ANTHROPIC_API_KEY: \${CLIPKIT_ANTHROPIC_API_KEY:-}
      CLIPKIT_DEEPGRAM_API_KEY: \${CLIPKIT_DEEPGRAM_API_KEY:-}
      CLIPKIT_OFFLINE_PICKER: \${CLIPKIT_OFFLINE_PICKER:-}
volumes:
  clipkit-data:
YAML

# ---- the clipkit command -----------------------------------------------------------------------------------------------------------------------
cat > clipkit <<'SH'
#!/bin/sh
# Controls Clipkit: clipkit start | stop | update | logs | status | open | link
set -eu
cd "$(dirname "$0")"
compose() { docker compose --project-name clipkit "$@"; }
port() { sed -n 's/^CLIPKIT_PORT=//p' .env | head -n 1; }
token() { sed -n 's/^CLIPKIT_TOKEN=//p' .env | head -n 1; }
link() { echo "http://localhost:$(port)/?token=$(token)"; }
case "${1:-help}" in
  start) compose up -d; link ;;
  stop) compose down; echo "Clipkit is stopped. Your videos and settings are kept. Start it again with: clipkit start" ;;
  update)
    if grep -q '^CLIPKIT_IMAGE=' .env; then compose pull || true; else [ -d src/.git ] && git -C src pull --ff-only || true; fi
    compose up -d --build; link ;;
  logs) compose logs -f --tail 100 ;;
  status) compose ps ;;
  link) link ;;
  open) if command -v open >/dev/null 2>&1; then open "$(link)"; elif command -v xdg-open >/dev/null 2>&1; then xdg-open "$(link)"; else link; fi ;;
  *) echo "Usage: clipkit start | stop | update | logs | status | open | link" ;;
esac
SH
chmod +x clipkit

# ---- start -----------------------------------------------------------------------------------------------------------------------------------
say "Starting Clipkit (the first time this builds the app: expect 10 to 30 minutes) ..."
if [ -n "$IMAGE" ]; then
  docker compose --project-name clipkit pull || say "(Could not pull $IMAGE: using the copy on this computer, if there is one.)"
  docker compose --project-name clipkit up -d
else
  docker compose --project-name clipkit up -d --build
fi

port="$(sed -n 's/^CLIPKIT_PORT=//p' .env | head -n 1)"
token="$(sed -n 's/^CLIPKIT_TOKEN=//p' .env | head -n 1)"
i=0
until curl -fsS -H "Authorization: Bearer $token" "http://127.0.0.1:$port/api/health" >/dev/null 2>&1; do
  i=$((i + 1))
  [ "$i" -gt 60 ] && stop_with "Clipkit started but does not answer yet. See what it says with:  $DIR/clipkit logs"
  sleep 2
done

say ""
say "Clipkit is running. Open this link:"
say ""
say "    http://localhost:$port/?token=$token"
say ""
say "The first screen asks for an AI key (paste it there; it is kept encrypted in Clipkit's own storage)."
say "Later:  $DIR/clipkit stop | start | update | logs"
