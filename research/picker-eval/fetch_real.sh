#!/bin/bash
# Downloads and transcribes the six eval podcasts once into the shared base home.
export CLIPKIT_HOME=$HOME/clipkit/work/eval-homes/base
export CLIPKIT_RESOURCES=/Users/joey/clipkit/apps/desktop/src-tauri/resources
BIN=/private/tmp/claude-501/-Users-joey--t3-scratch-2026-11-21-what-if-we-build-a-1fd3756a/5cc9515f-9b1a-4d5b-9f3c-7dbfa974f4b2/scratchpad/clipkit-new7
for id in LoLEiMBEj0I XJIKMZpzYeM 8ETRd0mgWAI; do
  echo "== $id fetch"; $BIN fetch "https://www.youtube.com/watch?v=$id" > $CLIPKIT_HOME/fetch-$id.log 2>&1; echo "exit $?"
  echo "== $id transcribe"; $BIN transcribe "https://www.youtube.com/watch?v=$id" --language en > $CLIPKIT_HOME/transcribe-$id.log 2>&1; echo "exit $?"
done
echo ALLDONE
