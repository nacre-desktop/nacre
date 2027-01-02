# Changelog

## Unreleased

Nacre's compositor is now called Lamella; it was nacre-niri. An upgrade replaces the package
and keeps your settings, and the session at the login screen is "Nacre (Lamella)". Your own
shortcuts stay in `~/.config/nacre/niri/custom.kdl`.

Stacks, once also called collections and desks, work across screens. Super+Ctrl+1 to 9 brings
a stack to this screen and trades if another screen shows it, Super+Ctrl+Shift+1 to 9 sends the
window to a stack, Super+Ctrl+R rotates the stacks around the screens, and Super+Ctrl+Alt+Left
or Right trades with the next screen. When you plug in the same screens again, their stacks
come back, with a button to undo it. In the view of all stacks you can rename stacks, drag them
and turn the row with the trackpad: two fingers sideways over the middle stack slide its
windows, two fingers anywhere else or three fingers turn the row.

On Lamella, Super+Tab shows the current stack only; the others are in the view of all
stacks, Super+Shift+Tab. After a login, a named stack no longer takes the place of a main
stack that has no name. Holding an arrow key in the view of all stacks turns them in one even
movement instead of jumping.

The top bar names the current stack once there are several, over a short dash for each stack
with the current one lit, and shows no mark for a single one. Click the name for the stack
menu, or scroll on it to switch; picking a stack in the menu leaves the pointer where it is.
The circles are still a choice in Settings > Top bar > Stack style. Menus and labels say
"stack" instead of "desk", and one without a name is "Stack 1", "Stack 2" and so on.

An update draws the app icons and the terminal logo again, so a new look does not wait for the
next wallpaper. A stack can show its own wallpaper again. Inside tmux, the terminal greeting shows Nacre's logo
as text instead of the distribution's.

AI chats, AI tasks and the sign-in window open with Nacre's terminal settings, so they no
longer draw a second title bar. The AI panel also lists chats you started yourself in your
home folder, including those from before you installed Nacre.

On niri and Lamella, a two-finger tap or press on the touchpad right-clicks. Tap to click
and ignoring the touchpad while typing now start on, as Settings already showed.

The D-Bus library no longer has a deadlock that could stop Nacre from answering other
programs (RUSTSEC-2026-0752).

A slow boot service no longer holds the first Nacre login on a black screen. New AI
chats start with the assistant that is installed when none is chosen, Claude Code is
found in `~/.local/bin`, and an assistant you don't have no longer shows "Request
failed" above the chat list. The installer runs from one command.

Volume keys and the volume slider change the sound card's own volume again. They only
moved Nacre's number, so it could say 100% while the speakers stayed quiet. Claude
chats open ready to type, without asking to trust Nacre's own chat folder. With the
screen frame, notifications slide down out of the bar in the frame's color.

Events can be added, changed and deleted on the control center's Calendar page: pick a
day, type a title and, if it has one, a time. They are kept in
`~/.local/share/nacre/calendar.ics`; a calendar file you chose yourself is still only
read. Events written in local time no longer move an hour across a summer-time change.

Text sits in the middle of its button: the clock, the way back to the control center,
Wi-Fi, Bluetooth, Settings and dialogs. Nacre's own font placed its letters too high, and
button labels were drawn from the top of the button.

The Brain's graph is a turning 3D ball with one cluster per world, and shows which notes
an AI chat used. A note that names a new company or project only in its text is filed
under it. A chat's window title says so when it is waiting for you, and the Brain skill is
linked for Claude Code.

The Bluetooth, Wi-Fi and Sound pages have their own switch next to the title. When the
Bluetooth service is not running, as on a new Arch install, the page says that Bluetooth
is turned off and its switch starts the service; setup offers it too. Switching Bluetooth
on also clears a software block on its radio.

A terminal that runs Claude or Codex has the AI chat icon in the bar, however the chat was
started.

The control center's front page fits without scrolling. Rows are for what has a level, a
choice or its own page; plain switches and actions are buttons under Quick actions, and
notifications have a bell with a count at the top. The volume row leads to the Sound page.

On the dashboard, the music card appears only while something plays, Weather asks for a city
when none is set, and old data is named in quiet text instead of red. Its "Customize pages"
button is gone: Settings has the same choice under Panels & edges.

Super+B opens the Brain on a packaged install. Its command, and `nacre-menu`, were
installed without permission to run; `nacre update` repairs an existing install.

A package built under `~/.cache`, where AUR helpers build, updates again. It recorded no
first-login defaults, so `nacre update` stopped with "Local edit preserved" on the files
Nacre's own colors rewrite.

Use the pinned standalone Rust Orient binary for all palette calculations and
template rendering. Provision an immutable native runtime; retain Pillow for
desktop image previews. The gallery and current wallpaper colors are unchanged.

General shortcuts use Super+Space for the launcher, Super+Enter for the selected
terminal, Super+E for Files, Super+I for Settings, Super+Tab for overview and
Super+L to lock. Super+A opens optional AI; the palette moves to Super+Ctrl+Space.
Super+Escape and Super+X open power controls, Super+Ctrl+Left/Right switches
workspaces, and Super+Shift+S also captures an area. Numbered workspace shortcuts
cover 1–10 (0 selects 10). Scratchpad, group cycling and help use accessible
letter/navigation/function keys; emoji also has Super+Ctrl+E for layouts with
shifted punctuation. Browser uses the default-app route; personal editor/chat/music
and startup/rest script bindings are removed from the general base. Local shortcut
overrides remain user-owned. README and the live shortcut guide follow the defaults.

Corner notifications stay visible while the top dashboard is open.

An empty startup profile performs no process launches or workspace changes. AI
launch actions use the current workspace unless a profile explicitly assigns one.

Workspace pearls flow from primary through secondary to tertiary, with softened
number ink. They show their numbers and window occupancy. Only the active pearl
expands with up to three quiet window symbols and an overflow count. The
pearls-only preference keeps numbers, hover details and workspace switching.

Edge panels can detach into ordinary Nacre windows and dock again. Launcher and
dashboard navigation is independent; data and samplers stay shared. Optional AI
conversations move between views with draft and ownership recovery. Pearl grips,
pop-out controls and Super+Ctrl+D support the feature; Settings can disable it.

On Lamella, Super+Shift+Tab shows all stacks at once. Rotate them with the arrow keys
or the mouse wheel, open one with Enter, add one with N and remove one with Delete; its
windows move to the stack before it. Super+Tab is unchanged.

## 0.1.0-dev.2

Use the system keyboard layout at first install, with US as the fallback. Smaller
4K demo wallpapers, neutral example data, clearer install/contributor guides and
public screenshots improve the development preview. The desktop pins Pillow while
Orient supports Pillow 11–12 for library users.

Nacre system notifications use a palette-aware shell-and-bell mark. Third-party
apps retain their own icons, and the mark is reusable in future panel headers.

Use MIT-licensed Orient 0.1.0-dev.4. Nacre remains GPL-3.0-only; palette and template
behavior are unchanged.

## 0.1.0-dev.1

Initial Nacre development preview: wallpaper-shaped colors, a universal launcher,
Settings, Colors and Welcome, optional AI/Brain, numbered workspaces and configurable
personal profiles. Supports static/animated wallpapers, dark/light palettes and
managed updates with rollback. Uses the independently versioned Orient engine.
