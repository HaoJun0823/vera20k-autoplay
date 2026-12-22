#!/usr/bin/env bash
# 3x repeated identical-input timing runs (execute after 8T/16T 18k complete).
# Must not run concurrently with 18k matrices (CPU contention).
set -u
root="E:/Projects/vera20k-federation-12g3"
cd "$root" || exit 99
SERVER="E:/Projects/vera20k-autoplay/target/owned-worktrees/3820cf828dec7d9d/fast/vera20k-native-server.exe"
RETAIL="I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II"
MAP="$root/tests/maps/battle.map"
for i in 1 2 3; do
  OUT="$root/evidence/12o5/repeat-timing/run$i"
  bash "$root/evidence/12o5/run_step.sh" "repeat_timing_$i" \
    "python -m tools.federation_12n matrix --server \"$SERVER\" --ra2-dir \"$RETAIL\" --map \"$MAP\" --out \"$OUT\" --cpus 24,25,26,27,28,29,30,31 --workers 3 --computers 3 --seed 24301 --mode 1 --session 100 --cols 2 --rows 1 --halo 2 --tick-ms 66 --numeric-demand 4096 --frames 600"
done
