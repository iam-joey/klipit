#!/bin/sh
# Makes everything Clipkit Cloud needs on Cloudflare. Changes nothing without --apply.
#   ./setup.sh staging|production [--apply] [--settings <file>]
exec node "$(dirname "$0")/lib/setup.mjs" "$@"
