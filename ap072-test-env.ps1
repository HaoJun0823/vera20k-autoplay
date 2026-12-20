# AP072 native-runtime evidence test environment
# Run this in the SAME PowerShell session that launches vera20k.exe, e.g.:
#   . .\ap072-test-env.ps1
#   & "E:\Projects\vera20k-autoplay\target\owned-worktrees\ae136fdc2a7d7d58\fast\vera20k.exe"
# Dot-source (. \) keeps the variables in the current session; plain execution
# would set them only in the child process and they would be lost afterwards.

$env:AUTOPLAY_U13_PROFILE = "1"       # U13 CPU/timing diagnostics
$env:AUTOPLAY_HONEST = "1"            # observation-limited (honest) play
$env:RUST_LOG = "info,skylyn_ap072_native=debug"  # opt-in AP072 native trace

Write-Host "AP072 test env set:"
Write-Host "  AUTOPLAY_U13_PROFILE = $env:AUTOPLAY_U13_PROFILE"
Write-Host "  AUTOPLAY_HONEST      = $env:AUTOPLAY_HONEST"
Write-Host "  RUST_LOG             = $env:RUST_LOG"
start "E:\Projects\vera20k-autoplay\target\owned-worktrees\ae136fdc2a7d7d58\fast\vera20k.exe"