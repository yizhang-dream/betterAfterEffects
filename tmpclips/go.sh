#!/bin/bash
{ gh release download v0.2.5 -R FELIXDAD/betterAfterEffects -p '*windows.zip' -D "$RUNNER_TEMP/z" && cd "$RUNNER_TEMP/z" && 7z x -y -orel ./*.zip | tail -3; ls -la rel | head -8; cd - >/dev/null
python tmpclips/run_w.py "$RUNNER_TEMP/z/rel/bae.exe"; echo "code $?"; tail -5 err.txt; } 2>&1 | sed 's/^/SHOW /'
