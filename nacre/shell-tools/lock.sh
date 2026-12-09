#!/bin/sh
# Nacre's one lock command; the loginctl lock-session shim and hypridle's lock_cmd run it.
# Clasp locks. Hyprlock, given this script's arguments (e.g. -c CONFIG), is the fallback:
# `clasp lock --wait-ready` exits 0 once the compositor confirms the lock or it joins a held
# one, and fails only before that, so hyprlock never stacks over a lock Clasp holds.
set -u
uid=$(id -u)
pgrep -u "$uid" -x hyprlock >/dev/null && exit 0
# Each locker runs in its own transient scope. Restarting a caller (hypridle, the daemon) stops its
# cgroup, and the session menu's timeout kills its child: neither may take the lock screen down
# and leave the compositor's bare "locked" screen. Without a user manager: the caller's, as before.
manager=${XDG_RUNTIME_DIR:-/run/user/$uid}/systemd/private
scoped() {
    name=$1
    shift
    if command -v systemd-run >/dev/null 2>&1 && [ -S "$manager" ]; then
        systemd-run --user --scope --collect --quiet --unit="nacre-lock-$$-$name" "$@"
    else
        "$@"
    fi
}
clasp_lock() {
    set -- --wait-ready
    palette=$HOME/.local/state/nacre/presentation.json
    [ -f "$palette" ] && set -- "$@" --palette "$palette"
    # hyprlock.conf's still (lock_config::lock_image); none on a fresh home. A slow helper
    # must not hold up the lock.
    still=$(timeout 2 "$HOME/.local/share/nacre/shell/tools/nacre-helper" lock-image) || still=
    [ -f "$still" ] && set -- "$@" --wallpaper "$still"
    # niri drops a spawned command's stderr; Clasp's lock keeps this journal stream.
    scoped clasp systemd-cat -t clasp clasp lock "$@"
}
if command -v clasp >/dev/null 2>&1; then
    clasp_lock && exit 0
    # Per user: another account's Clasp must not stop this session from locking.
    pgrep -u "$uid" -x clasp >/dev/null && exit 0
fi
scoped hyprlock hyprlock "$@" && exit 0
# The scope could not start (or hyprlock died): lock directly, failing closed.
pgrep -u "$uid" -x hyprlock >/dev/null && exit 0
exec hyprlock "$@"
