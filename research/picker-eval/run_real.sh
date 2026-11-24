#!/bin/bash
# usage: run_real.sh <old|new>   (run from a copy in the eval-homes folder next to old/, new/ and clipkit-old, clipkit-new)
# fetch_real.sh downloads and transcribes the six podcasts once into eval-homes/base; then cp -cR base/videos into old/ and new/.
D=$(cd "$(dirname "$0")" && pwd); side=$1
export CLIPKIT_HOME=$D/$side
export CLIPKIT_RESOURCES=/Users/joey/clipkit/apps/desktop/src-tauri/resources
for id in 8ETRd0mgWAI KmZKA_DG4-0 MUiltjUBDdI XJIKMZpzYeM seWlwD8-5hg LoLEiMBEj0I; do
  echo "== $id"; $D/clipkit-$side pick "https://www.youtube.com/watch?v=$id" --type podcast > $D/$side/pick-$id.out 2>&1; echo "exit $?"
done
echo ALLDONE
