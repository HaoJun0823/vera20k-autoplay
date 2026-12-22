#!/usr/bin/env bash
# Run one Gate B/C/E command; keep full stdout/stderr, command and real exit code.
set -u
name="$1"
shift
cmd="$*"
root="E:/Projects/vera20k-federation-12g3"
logdir="$root/evidence/12o3-gates"
cd "$root" || exit 99
{
  echo "=== $name ==="
  echo "started_utc=$(date -u +%FT%TZ)"
  echo "cwd=$(pwd)"
  echo "command: $cmd"
  echo "head=$(git rev-parse HEAD)"
  echo "--- output ---"
} > "$logdir/$name.log"
bash -c "$cmd" >> "$logdir/$name.log" 2>&1
rc=$?
{
  echo "--- end output ---"
  echo "exit_code=$rc"
  echo "finished_utc=$(date -u +%FT%TZ)"
} >> "$logdir/$name.log"
printf '%s\texit=%s\t%s\n' "$name" "$rc" "$cmd" >> "$logdir/commands_and_exitcodes.txt"
printf '%s exit=%s\n' "$name" "$rc"
exit "$rc"
