# Troubleshooting

Symptom first, then what to run. The longer mechanics are in [Recovery](recovery.md).

## First: get a support report

```sh
nacre doctor --report      # Markdown
nacre doctor --json        # redacted JSON
```

Nothing is uploaded. Read it before you share it; free-text log lines can
contain paths.

## The bar or panels are gone

- Press Super+Z. It hides and shows the whole shell.
- Check the shell service:

  ```sh
  systemctl --user is-active nacre-shell.service
  journalctl --user -u nacre-shell.service --no-pager -n 50
  ```

- If the shell keeps restarting, the fallback service picks a previous healthy
  shell copy on its own. To do it by hand:

  ```sh
  nacre ui-shell rollback
  ```

## Black screen or stuck at login

1. Press Ctrl+Alt+F3 and log in on the text console.
2. Look before you restart anything:

   ```sh
   journalctl --user -u nacre-shell.service --no-pager -n 50
   nacre doctor --report
   ```

3. If the graphical session is dead, stop it and go back to the greeter:

   ```sh
   uwsm stop
   ```

4. Without a login manager, start a session from the TTY:

   ```sh
   nacre session nacre-niri     # or: nacre session niri / nacre session hyprland
   ```

   On a source install (`nacre/shell-tools/install.py`), `nacre session refresh`
   regenerates and validates its prepared niri session without starting it.

## A setting change broke something

- Change it back in Settings; that is always safe.
- A managed update went wrong: log out, switch to a TTY and run `nacre rollback`.
  It restores Nacre's managed private files. It won't run while your session is
  open, it does not undo system packages, and it refuses to overwrite files you
  edited since.
- To reset one stored preference file, log out first and work from a TTY
  (`systemctl --user is-active nacre-shell.service nacre-daemon.service` must say
  `inactive` or `failed` for both), back up
  `~/.config/nacre`, then follow the
  [safe reset steps](recovery.md#how-do-i-reset-settings-safely). Never delete
  the whole directory: profiles and panel layouts live there too.

## "Nacre destination busy or unsafe"

The daemon (`journalctl --user -u nacre-daemon.service`) and `nacre setup` print
this when another Nacre writer holds `~/.config/nacre` or `~/.local/state/nacre`,
or when a folder on the way there is unsafe; then the message names the folder and
why. Symlinked folders are fine: `/home` on another disk, or `~/.config` or
`~/.config/nacre` linked into a dotfiles repo (GNU Stow), is followed once at
start and the real folders are checked. Fix the named folder, for example
`chmod go-w <folder>`, then restart the daemon. If you re-point a link while
Nacre runs, it stops writing there until you restart the daemon.

## Compositor config errors

```sh
nacre-niri validate --config ~/.config/nacre/niri/nacre-niri.kdl  # nacre-niri
niri validate --config ~/.config/nacre/niri/config.kdl              # stock niri
hyprctl configerrors                                                # Hyprland
```

On niri, your own overrides are in `~/.config/nacre/niri/custom.kdl`. Reload
with Super+Shift+R. If it has an error at login, the session starts without it
and a notification shows niri's message; fix it and log in again.

## No Wi-Fi, Bluetooth or sound tiles

They appear only when the service is there: NetworkManager for Wi-Fi, BlueZ for
Bluetooth, PipeWire with WirePlumber for sound. Check `systemctl status
NetworkManager bluetooth` and `systemctl --user status pipewire wireplumber`.
Night light on niri needs `wlsunset`. Screen recording with sound needs `pactl`.

## Screen sharing shows nothing

Discord, browsers and OBS share the screen through the desktop portal. On niri
that is `xdg-desktop-portal-gnome`, which the Nacre niri session packages
install. If no share picker appears, check `pacman -Q xdg-desktop-portal-gnome`
(Hyprland: `xdg-desktop-portal-hyprland`), install it if missing, then log out
and back in.

## The screen does not lock

Nacre's own lock paths (Super+L, the power key, the Lock action, idle and
before-sleep locking) start the lock screen, Clasp, directly; Clasp's messages are
in `journalctl -t clasp`. If Clasp is missing or cannot lock, `hyprlock` locks
instead. A lock that comes from outside Nacre, such as `loginctl lock-sessions`
run by an administrator, goes through hypridle, which starts the same lock.
If the lock screen crashes, the screen stays locked (red on niri): press Super+L
to bring it back. hypridle picks its logind session once, when it starts, so after you log
in on a tty while an older ssh or VT session of yours is open, it can be listening
on that other session. Once that session closes, outside lock requests do nothing.
Log out and back in, or run `systemctl --user restart hypridle.service` (on niri:
`nacre-niri-lock.service`).

## Updates

```sh
nacre update
```

runs the system update, then shows Nacre's setup plan and asks before applying
it. The bar's Updates item uses the same path. If the compositor or shell
changed, log out and back in.

## Where things are

| What | Where |
| --- | --- |
| Shell and fallback logs | `journalctl --user -u nacre-shell.service`, `-u nacre-ui-shell-fallback.service` |
| Preferences | `~/.config/nacre` |
| Release and rollback records | `~/.local/state/nacre/releases` |
| Caches (safe to delete when the shell is stopped) | `~/.cache/nacre` |
| Files Nacre owns, by module | `nacre status --files` |
| What uninstall would remove | `nacre uninstall --plan` |
| Battery backstop for every desktop on this machine: UPower powers off at 3 % | `/etc/UPower/UPower.conf.d/60-nacre-critical.conf` (package nacre; pacman keeps a local edit) |
| Travel time zone: GeoClue gives the user daemon a fix without an agent | `/etc/geoclue/conf.d/90-nacre-timezone.conf` (package nacre; pacman keeps a local edit) |
| Travel time zone: wheel in an active local session sets the zone without a password prompt | `/usr/share/polkit-1/rules.d/60-nacre-timezone.rules` (package nacre; override with a lower-numbered rule in `/etc/polkit-1/rules.d`) |

## Uninstall

```sh
nacre uninstall --plan
nacre uninstall --purge               # add --purge-data to drop chats and AI/Brain state too
sudo pacman -Rns $(pacman -Qq | grep -E '^(nacre|clasp$|orient$)')
systemctl --user daemon-reload
```

Brain notes and your own wallpapers are never removed. The pacman repository
entry and key stay until you remove them from `/etc/pacman.conf` and
`/etc/pacman.d/nacre-dev.conf`.
