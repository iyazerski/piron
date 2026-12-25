#!/bin/sh
# Killing wsl.exe alone can leave npm running in Linux. Keep stdin open as a
# lease and stop only this install's process group when the app closes it.
setsid "$HOME/.local/bin/piron" pi-setup "$1" </dev/null &
installer=$!
exec 3<&0
(
  read -r _ <&3 || :
  kill -KILL "-$installer" 2>/dev/null || true
) &
watcher=$!
wait "$installer"
status=$?
kill "$watcher" 2>/dev/null || true
exit "$status"
