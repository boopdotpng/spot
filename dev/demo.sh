#!/bin/sh
# The TUI without the music: a debug player with no login, network or sound (src/demo.rs), on a
# copy of this Mac's cached lists and covers, so a real player goes on undisturbed.
#   dev/demo.sh start | attach | stop | spot <command>…
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
dir="${SPOT_DEMO_DIR:-${TMPDIR:-/tmp}/spot-demo}"
spot="${SPOT_BIN:-$root/target/debug/spot}"
export XDG_CACHE_HOME="$dir/cache" XDG_CONFIG_HOME="$dir/config" SPOT_DEMO=1
case "${1:-attach}" in
  start)
    mkdir -p "$XDG_CACHE_HOME/spot" "$XDG_CONFIG_HOME/spot"
    # never the login (credentials.json, refresh_token), the socket or the lock
    for f in art artists lists releases playlists shows recent last pinned sort episodes continuing; do
      [ -e "$XDG_CACHE_HOME/spot/$f" ] || cp -Rc "$HOME/.cache/spot/$f" "$XDG_CACHE_HOME/spot/$f" 2>/dev/null || true
    done
    nohup "$spot" --headless >"$dir/out" 2>&1 &
    for _ in 1 2 3 4 5 6 7 8 9 10; do sleep 0.3; [ -S "$XDG_CACHE_HOME/spot/sock" ] && break; done
    ;;
  stop) "$spot" quit ;;
  attach) exec "$spot" ;;
  spot) shift; exec "$spot" "$@" ;;
esac
