#!/bin/sh
# Starts Clipkit in the container. A thinking model that is given as a key in the environment is set up for the person: there is no Claude Code to sign in to in a
# container, so the services that take a key are listed in /data/providers.json (the engine's own file for them) when that file is not there yet. The key stays in
# the environment (CLIPKIT_<ID>_API_KEY, found by the engine under the service's id); the file holds none.
set -eu
data="${CLIPKIT_DATA_DIR:-/data}"
mkdir -p "$data"
file="$data/providers.json"
if [ ! -e "$file" ]; then
  entries=""
  add() { # id label base_url model
    entries="${entries:+$entries,}{\"id\":\"$1\",\"label\":\"$2\",\"base_url\":\"$3\",\"model\":\"$4\"}"
  }
  [ -n "${CLIPKIT_ANTHROPIC_API_KEY:-}" ] && add anthropic "Claude (Anthropic API)" "https://api.anthropic.com/v1" "${CLIPKIT_ANTHROPIC_MODEL:-claude-sonnet-5-5}"
  [ -n "${CLIPKIT_OPENAI_API_KEY:-}" ] && add openai "OpenAI" "https://api.openai.com/v1" "${CLIPKIT_OPENAI_MODEL:-gpt-4o}"
  [ -n "${CLIPKIT_DEEPSEEK_API_KEY:-}" ] && add deepseek "DeepSeek" "https://api.deepseek.com/v1" "${CLIPKIT_DEEPSEEK_MODEL:-deepseek-chat}"
  [ -n "${CLIPKIT_OPENROUTER_API_KEY:-}" ] && add openrouter "OpenRouter" "https://openrouter.ai/api/v1" "${CLIPKIT_OPENROUTER_MODEL:-anthropic/claude-sonnet-5.5}"
  [ -n "$entries" ] && printf '[%s]\n' "$entries" > "$file"
fi
exec "$@"
