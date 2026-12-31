#!/bin/sh
# Puts the API, the database migrations, the website (and the engine, when deploy/modal is there) live. Run setup.sh first.
#   ./deploy.sh staging|production [--apply] [--settings <file>] [--skip-modal] [--allow-dirty]
exec node "$(dirname "$0")/lib/deploy.mjs" "$@"
