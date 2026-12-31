#!/bin/sh
# The one command: setup.sh, then deploy.sh, with the same arguments. A dry run without --apply.
#   ./go-live.sh staging|production [--apply]
here=$(dirname "$0")
"$here/setup.sh" "$@" && exec "$here/deploy.sh" "$@"
