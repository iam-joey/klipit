#!/bin/bash
# Offline picking eval: runs `clipkit pick` on cached videos with the user's own claude CLI (model sonnet).
# usage: EVAL=<dir> run_eval.sh <side> <clipkit binary>
# EVAL holds eval/<side>/ homes (CLIPKIT_HOME) with videos/<key>/{video.json,transcript.json,speech.wav,moments.json}
# copied from a real home (without picks.json, so each side asks the model fresh). Outputs go to $EVAL/eval/<side>-<key>.out.
# Then: EVAL=<dir> python3 -I analyze.py   (or pooled.py for two runs per side: old,old2 / new,new2)
S=${EVAL:?set EVAL to the eval folder}
side=$1; bin=$2
export CLIPKIT_HOME=$S/eval/$side
export CLIPKIT_RESOURCES=${CLIPKIT_RESOURCES:-$(cd "$(dirname "$0")/../.." && pwd)/apps/desktop/src-tauri/resources}
for v in youtube-gbeXe_o-Xf4 youtube-z08stOX8qes youtube-Ajqs89SzDJ0 youtube-kR8bhkVAgBY; do
  t=podcast; [ $v = youtube-kR8bhkVAgBY ] && t=gaming
  echo "== $v"
  $bin pick "https://www.youtube.com/watch?v=${v#youtube-}" --type $t > "$S/eval/$side-$v.out" 2>&1
  echo "exit $?"
done
echo ALLDONE
