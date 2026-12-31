#!/bin/sh
# The one command: setup.sh, then deploy.sh, with the same arguments. A dry run without --apply.
#   ./go-live.sh staging|production [--apply]
here=$(dirname "$0")
cat >&2 <<'BYHAND'
By hand, before anyone's video is taken (docs/integrations/retention.md):
  - Groq console, Settings > Data Controls: Zero Data Retention on.
  - OpenRouter privacy settings: "ZDR only", input/output logging off.
Only if PAYMENTS_ENABLED=true (docs/integrations/dodo.md):
  - Dodo dashboard: abandoned cart recovery off (a recovered payment would give no credits).
  - Staging (Dodo test mode, free test cards, real engine money): SIGNUPS=invite, never open.
BYHAND
"$here/setup.sh" "$@" && exec "$here/deploy.sh" "$@"
