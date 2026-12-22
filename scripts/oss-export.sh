#!/bin/bash
# Makes the public Clipkit repository: a copy of the current tree without the private files, checked for secrets, as ONE new commit in a new git
# repository (the old history is never carried over). It does not push and does not add a remote.
#
#   scripts/oss-export.sh [<target folder>]          default ~/clipkit-public
#
# What it reads (all checked in):
#   oss-exclude.txt            what to leave out (docs/oss/audit.md says why)
#   scripts/oss-replace.txt    literal text to swap in the copy (real song names in mock data and tests)
#   scripts/oss-denylist.txt   patterns that must not be anywhere in the copy
#   scripts/oss-scan-allow.txt files the key scan skips (fake keys in tests)
# Environment:
#   CLIPKIT_PUBLIC_REPO   "owner/name" of the public GitHub repository; swapped in for the private repository's name. Without it the
#                         private name is still in app.json and the updater setting, so the scan fails (decide the name first).
#   OSS_AUTHOR_NAME, OSS_AUTHOR_EMAIL   the commit's author and committer (default "Clipkit Contributors" <contributors@users.noreply.github.com>)
#   OSS_FORCE=1           replace a target folder that already holds a previous export
#   OSS_NO_COMMIT=1       stop after the scan (no git init)
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
target="${1:-$HOME/clipkit-public}"
case "$target" in /*) ;; *) target="$PWD/$target" ;; esac
author_name="${OSS_AUTHOR_NAME:-Clipkit Contributors}"
author_email="${OSS_AUTHOR_EMAIL:-contributors@users.noreply.github.com}"

die() { echo "oss-export: $*" >&2; exit 1; }

case "$target/" in "$repo"/*) die "the target must be outside the repository ($repo)";; esac
if [ -e "$target" ] && [ -n "$(ls -A "$target" 2>/dev/null)" ]; then
  [ "${OSS_FORCE:-0}" = 1 ] || die "$target is not empty (OSS_FORCE=1 replaces it)"
  rm -rf "$target"
fi
mkdir -p "$target"

cd "$repo"
patterns="$(grep -vE '^\s*(#|$)' oss-exclude.txt)"

# 1. The files: tracked, plus new ones git does not ignore (so node_modules, target and work folders never come).
list="$(mktemp)"; trap 'rm -f "$list"' EXIT
git ls-files -co --exclude-standard -z | tr '\0' '\n' | sort -u | while IFS= read -r path; do
  [ -f "$path" ] || continue
  skip=0
  while IFS= read -r pattern; do
    case "$pattern" in
      */) case "$path" in "$pattern"*) skip=1; break;; esac ;;
      *) case "$path" in $pattern) skip=1; break;; esac ;;
    esac
  done <<< "$patterns"
  [ "$skip" = 1 ] || printf '%s\n' "$path"
done > "$list"
total="$(wc -l < "$list" | tr -d ' ')"
tar -cf - -T "$list" | tar -xf - -C "$target"
echo "copied $total files to $target"

# 2. Swaps in the copy.
python3 -I - "$target" "$repo/scripts/oss-replace.txt" "${CLIPKIT_PUBLIC_REPO:-}" "$list" <<'PY'
import sys, pathlib
target, rules_file, public_repo, listfile = sys.argv[1:5]
rules = []
for line in open(rules_file, encoding="utf-8"):
    line = line.rstrip("\n")
    if line and not line.startswith("#") and "=>" in line:
        old, new = line.split("=>", 1)
        rules.append((old, new))
if public_repo:
    rules.append(("iam-joey/klipit", public_repo))
changed = 0
for name in open(listfile, encoding="utf-8").read().split("\n"):
    if not name:
        continue
    path = pathlib.Path(target, name)
    try:
        text = path.read_text(encoding="utf-8")
    except (UnicodeDecodeError, OSError):
        continue  # binary
    new = text
    for old, to in rules:
        new = new.replace(old, to)
    if new != text:
        path.write_text(new, encoding="utf-8")
        changed += 1
print(f"swapped text in {changed} files")
PY

# 3. The scan. Every finding is printed; any finding fails the export.
findings=0
report() { echo "FOUND $1"; findings=$((findings + 1)); }
cd "$target"
allowed() { local path="$1" pattern; while IFS= read -r pattern; do case "$pattern" in ''|'#'*) continue;; esac; case "$path" in $pattern) return 0;; esac; done < "$repo/scripts/oss-scan-allow.txt"; return 1; }

if command -v gitleaks >/dev/null 2>&1; then
  echo "scan: gitleaks"
  gitleaks detect --no-git --source "$target" --no-banner --redact -v >/tmp/oss-gitleaks.$$ 2>&1 || { cat /tmp/oss-gitleaks.$$; report "gitleaks reported secrets"; }
  rm -f /tmp/oss-gitleaks.$$
else
  echo "scan: gitleaks is not installed; using the built-in key patterns"
fi

hits_file="$(mktemp)"
# Placeholders that are fine: made-up home folders and addresses in tests and mock data, "@2x" picture names.
fine='(/Users/(you|me|someone|name|user|username)/|@[0-9]x\.png|example\.(com|org)|noreply)'
scan() { # label, extended regex, optional grep flag
  local label="$1" regex="$2" flag="${3:--e}" hit file
  grep -rIoHnE "$flag" "$regex" --exclude-dir=.git . 2>/dev/null | sed 's|^\./||' | grep -Ev "$fine" | while IFS= read -r hit; do
    file="${hit%%:*}"
    allowed "$file" && continue
    echo "FOUND $label: $(echo "$hit" | cut -c1-160)"
  done >> "$hits_file" || true
}

scan "key" '(sk-[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|EAA[A-Za-z0-9]{40,}|ghp_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|xox[abprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{35}|-----BEGIN [A-Z ]*PRIVATE KEY-----|[0-9]{9,}:AA[A-Za-z0-9_-]{30,})'
scan "absolute home path" '/Users/[A-Za-z][A-Za-z0-9_.-]*/' 
scan "email" '[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+\.[A-Za-z]{2,}'
scan "private address" '\b(192\.168\.[0-9]+\.[0-9]+|10\.[0-9]+\.[0-9]+\.[0-9]+|172\.(1[6-9]|2[0-9]|3[01])\.[0-9]+\.[0-9]+|100\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7])\.[0-9]+\.[0-9]+)\b'
while IFS= read -r regex; do
  case "$regex" in ''|'#'*) continue;; esac
  scan "denylist /$regex/" "$regex" -i
done < "$repo/scripts/oss-denylist.txt"
cat "$hits_file"
findings=$((findings + $(grep -c '^FOUND' "$hits_file" || true)))
rm -f "$hits_file"

if [ "$findings" -gt 0 ]; then
  echo "oss-export: $findings finding(s). Nothing was committed; fix them (or the lists in oss-exclude.txt, scripts/oss-*.txt) and run again. The copy is in $target." >&2
  exit 1
fi
echo "scan: clean"
[ "${OSS_NO_COMMIT:-0}" = 1 ] && exit 0

# 4. One new repository, one commit. No remote, no push.
git init -q -b main
git add -A
GIT_AUTHOR_NAME="$author_name" GIT_AUTHOR_EMAIL="$author_email" GIT_COMMITTER_NAME="$author_name" GIT_COMMITTER_EMAIL="$author_email" \
  git -c commit.gpgsign=false commit -q -m "Clipkit: initial open-source release"
echo "committed: $(git rev-parse --short HEAD) ($(git ls-files | wc -l | tr -d ' ') files), remotes: $(git remote | wc -l | tr -d ' ')"
echo "Not pushed. To publish: cd $target && git remote add origin <url> && git push -u origin main"
