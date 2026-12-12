#!/usr/bin/env bash
set -Eeuo pipefail
step="initialization"
failed() {
    local code=${1:-$?}
    trap - ERR
    printf '\nUpdate failed during %s (exit %s).\n' "$step" "$code" >&2
    if [[ -t 0 ]]; then read -r -p 'Press Enter to close.' || true; fi
    exit "$code"
}
trap failed ERR
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
# A preview/session code overlay can run in a single-user namespace. Pacman's
# DownloadUser and sudo must run with the host's real IDs and privileges.
if python3 "$script_dir/updates.py" --needs-host; then
    step="starting the host update service"
    printf 'Opening the package updater in your normal user session.\n'
    terminal_mode=--pipe
    if [[ -t 0 && -t 1 ]]; then terminal_mode=--pty; fi
    systemd-run --user --wait "$terminal_mode" --collect --quiet -- \
        /usr/bin/bash "$script_dir/updates.sh"
    exit 0
fi
if (( EUID == 0 )); then
    printf 'Run nacre update as your desktop user, without sudo.\n' >&2
    exit 1
fi
package_snapshot() {
    local -a packages=()
    mapfile -t packages < <(
        pacman -Qq | awk '/^(nacre.*|niri|hyprland|orient)$/'
    )
    if ((${#packages[@]})); then pacman -Q "${packages[@]}"; fi
}
if command -v gum >/dev/null; then
    palette="$HOME/.config/nacre/colors"
    accent=$(cat "$palette/primary" 2>/dev/null || printf '#808080')
    text=$(cat "$palette/onprimary" 2>/dev/null || printf '#ffffff')
    gum confirm --selected.background="$accent" --selected.foreground="$text" 'Update system packages now?' || exit 0
else
    read -r -p 'Update system packages now? [y/N] ' answer
    [[ "$answer" == [yY] ]] || exit 0
fi
step="recording installed Nacre package versions"
before_packages=$(package_snapshot)
step="package update preflight"
python3 "$script_dir/updates.py" --preflight
step="system package update"
package_status=0
if command -v paru >/dev/null; then
    helper="${NACRE_HELPER_BINARY:-$HOME/.local/share/nacre/shell/tools/nacre-helper}"
    aur_mode=$("$helper" aur-review policy 2>/dev/null | python3 -c 'import json, sys; print(json.load(sys.stdin)["mode"])' 2>/dev/null || true)
    printf 'Starting paru for the explicitly confirmed system package update.\n' >&2
    if [[ "$aur_mode" == native ]]; then
        printf 'AUR review mode: native (skipreview).\n'
        paru -Syu --skipreview || package_status=$?
    else
        printf 'AUR review mode: required.\n'
        paru -Syu || package_status=$?
    fi
elif command -v yay >/dev/null; then
    printf 'Starting yay for the explicitly confirmed system package update.\n' >&2
    yay -Syu || package_status=$?
else
    printf 'Starting pacman for the explicitly confirmed system package update.\n' >&2
    sudo pacman -Syu || package_status=$?
fi
# From here packages may be upgraded, so no later failure may skip Nacre setup
# or the status refresh: each step runs, and failures are listed at the end.
set +e
trap - ERR
after_packages=$(package_snapshot)
# A failed helper may still have upgraded packages (repositories first, AUR after).
if ((package_status)) && [[ "$after_packages" == "$before_packages" ]]; then
    failed "$package_status"
fi
status=0
problems=()
problem() {
    problems+=("$2")
    ((status)) || status=$1
}
((package_status)) && problem "$package_status" \
    "system package update (exit $package_status); retry with: nacre update"
if pacman -Qq nacre >/dev/null 2>&1; then
    # One run shows its plan and asks once, so the reviewed plan is the applied one.
    nacre setup || problem $? "Nacre setup (exit $?); retry with: nacre setup"
else
    printf 'Nacre is not installed from its package; skipping the setup review.\n'
fi
if command -v flatpak >/dev/null; then
    printf 'Starting flatpak for the explicitly confirmed Flatpak update.\n' >&2
    flatpak update || problem $? "Flatpak update (exit $?); retry with: flatpak update"
fi
changed_packages=$(join -a1 -a2 -e 'not-installed' -o 0,1.2,2.2 \
    <(sort <<<"$before_packages") <(sort <<<"$after_packages") |
    awk '$2 != $3 {print $1" "$2" -> "$3}')
if [[ -n "$changed_packages" ]]; then
    printf 'Changed packages:\n%s\n' "$changed_packages"
else
    printf 'no Nacre package changes\n'
fi
if grep -Eq \
    '^(niri|hyprland|nacre-niri|nacre-session-(niri|hyprland|nacre-niri)) ' \
    <<<"$changed_packages"; then
    printf 'Log out and back in to use the updated compositor.\n'
elif grep -Eq '^nacre ' <<<"$changed_packages"; then
    printf 'Restart the shell with: nacre restart\n'
fi
python3 "$HOME/.local/share/nacre/shell/tools/updates.py" --refresh ||
    problem $? "update status refresh (exit $?)"
if ((status)); then
    printf '\nUpdate finished, but these steps failed:\n' >&2
    printf '  %s\n' "${problems[@]}" >&2
    if [[ -t 0 ]]; then read -r -p 'Press Enter to close.'; fi
    exit "$status"
fi
read -r -p 'Update complete. Press Enter to close.' || true
