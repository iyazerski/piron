#!/bin/sh
# The tests symlink this launcher into a fresh agent directory.
set -eu
agent=$(dirname "$0")
extensions=$(dirname "$(dirname "$(readlink "$0")")")
case "$1" in
    install|remove|mcp) ;;
    --mode) set -- --tools bash --no-mcp --no-extensions --extension "$extensions/tests/provider.ts" "$@" ;;
    *) set -- --no-mcp --no-extensions --extension "$extensions/tests/provider.ts" "$@" ;;
esac
exec env -i PATH="$PATH" HOME="$agent" PI_CODING_AGENT_DIR="$agent" PI_OFFLINE=1 \
    PIRON_EXTENSION_CONFIG="${PIRON_EXTENSION_CONFIG:-}" \
    bun "$extensions/node_modules/.bin/pi" "$@"
