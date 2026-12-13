# First boot

You installed Nacre, logged out and picked the Nacre session. This page is what to
do in the first ten minutes.

<!-- media: media/hero.png — fresh session: bar at the top, workspace pearls, Welcome window open -->

## What is on screen

- **The bar** along the top. Left: workspace pearls, one per workspace. Middle:
  the title of the focused window. Right: status icons, the clock and a power
  button.
- **The frame**: a thin border around the desktop. Hover its left or right edge
  for a moment and a panel slides in. Hover the top middle for the dashboard.
- **Welcome** opens once and walks you through the main controls. Close it when
  you are done; `nacre-welcome` opens it again.

## Five keys

| Key | What it does |
| --- | --- |
| Super+Space | Launcher. Type an app name, a file name, `=2*21`, or `>` for actions. |
| Super+Enter | Terminal (Kitty by default). |
| Super+W | Wallpaper picker. Your colors follow the wallpaper you pick. |
| Super+I | Settings. Type to search a preference. |
| Super+K | The full shortcut list for your compositor. |

Super is usually the Windows key. The complete table is in [Keybindings](keybindings.md).

## Pick a wallpaper

1. A new install puts four demo wallpapers in `~/Pictures/Wallpapers`. Copy your
   own images there too; Nacre watches that folder, subfolders included.
2. Press Super+W and move along the strand with the arrow keys or the wheel.
   The desktop stays as it is until you pick.
3. Press Enter or click a wallpaper. The bar, frame, launcher and terminal
   recolor at once. To try another palette style (Natural, Pop and others) or
   switch dark and light, open Settings → Colors → Open Colors studio.

More in [Theming from a wallpaper](theming.md).

## Move around

- Super+1 to Super+9 (and Super+0 for 10) switch workspaces. Super+Shift+number
  moves the focused window there.
- Super+Tab opens the overview: every workspace and window
  on one screen.
- Super+Left/Right/Up/Down moves focus; add Shift to move the window instead.
- Super+Q closes a window. Super+F toggles fullscreen. Super+T floats it.

## The panels

- **Control center** (Super+C, or the middle of the right edge): a compact card
  with quick toggles over the Connect, Sound & display, System and Alerts tabs:
  Wi-Fi, Bluetooth, sound, brightness, power profile, Do Not Disturb, night light.
  Click a status icon in the bar for its own quick menu; the Wi-Fi, Bluetooth,
  sound and battery menus end in **Open control centre**, which opens the
  matching tab. Right-click the sound icon to mute. Scroll on the sound icon for
  volume.
- **Dashboard** (top lip, or Super+O): media, weather, system load. Click
  **Customize pages** at the bottom of the dashboard to add pages.
- **Notifications**: the bell in the bar opens the history.
- Hold Super and drag inside an open panel to lift it off its edge and use it as
  a window. Drag it back to dock. See [Detachable panels](detachable-panels.md).

## Lock, log out, power

Super+L locks. Super+Escape (or Super+X, or the bar's power button) opens the
power menu: lock, sleep, log out, restart and shut down. Log out, restart and
shut down ask once first.

The login screen keeps SDDM's own theme until you install Nacre's: Settings →
Lock & login → Install login theme (it asks for your password once).

## If something looks wrong

- Super+Z hides and shows the whole shell. Press it again if the bar vanished.
- `nacre doctor --report` writes a support report. Nothing is uploaded.
- [Troubleshooting](troubleshooting.md) covers a black screen, no bar, no sound
  and how to get back to a TTY.
