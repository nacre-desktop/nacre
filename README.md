<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/branding/nacre-dark.svg"><img src="assets/branding/nacre-light.svg" width="180" alt="Nacre icon"></picture></p>

<h1 align="center">Nacre</h1>

<p align="center"><strong>NAY-ker</strong> · mother-of-pearl</p>

<h3 align="center">A light, fast desktop in your wallpaper's true colors.</h3>

<p align="center">A Wayland desktop on <a href="https://github.com/nacre-desktop/lamella">Lamella</a>, with a native shell built on <a href="https://github.com/nacre-desktop/bead">Bead</a> and palettes from <a href="https://github.com/nacre-desktop/orient">Orient</a>.<br>
Pick a wallpaper and the bar, panels and launcher recolor to match, and your apps can follow.</p>

<p align="center"><a href="https://nacre-desktop.github.io/nacre/">Website</a> · <a href="docs/installation.md">Install</a> · <a href="docs/first-boot.md">First boot</a> · <a href="#a-tour">Tour</a> · <a href="#performance">Performance</a> · <a href="docs/keybindings.md">Keys</a> · <a href="docs/theming.md">Theming</a> · <a href="CHANGELOG.md">Changelog</a></p>

<p align="center"><a href="CHANGELOG.md"><img src="https://img.shields.io/badge/version-0.1.0-8cc9cd?style=for-the-badge&labelColor=211d27" alt="Version 0.1.0"></a> <a href="https://github.com/nacre-desktop/nacre/stargazers"><img src="https://img.shields.io/github/stars/nacre-desktop/nacre?style=for-the-badge&label=stars&labelColor=211d27&color=e9e2ef" alt="GitHub stars"></a> <a href="https://github.com/nacre-desktop/nacre/commits/main"><img src="https://img.shields.io/github/last-commit/nacre-desktop/nacre/main?style=for-the-badge&label=last%20commit&labelColor=211d27&color=8cc9cd" alt="Last commit"></a> <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-e9e2ef?style=for-the-badge&labelColor=211d27" alt="License GPL-3.0"></a> <a href="https://github.com/nacre-desktop/bead"><img src="https://img.shields.io/badge/built%20on-Bead-8cc9cd?style=for-the-badge&labelColor=211d27" alt="Built on Bead"></a></p>
<p align="center"><a href="docs/installation.md"><img src="https://img.shields.io/badge/Arch%20Linux%20%C2%B7%20CachyOS-8cc9cd?style=for-the-badge&logo=archlinux&logoColor=211d27" alt="Arch Linux and CachyOS"></a> <a href="docs/compatibility.md"><img src="https://img.shields.io/badge/Lamella%20%C2%B7%20niri%20%C2%B7%20Hyprland-e9e2ef?style=for-the-badge" alt="Lamella, niri and Hyprland"></a> <a href="https://nacre-desktop.github.io/nacre/"><img src="https://img.shields.io/badge/website-nacre--desktop.github.io%2Fnacre-8cc9cd?style=for-the-badge&labelColor=211d27" alt="Website"></a></p>

<p align="center"><img src="assets/screenshots/hero.webp" alt="A Nacre desktop over a red illustration of a woman aiming a rifle: the bar along the top, the clock, calendar and weather on the left, system stats and the song playing on the right, and the media strip with its visualizer along the bottom, all in the wallpaper's colors"></p>

Lamella is Nacre's fork of the niri scrolling compositor. Stock niri and
Hyprland work too, with fewer features (see the [compatibility table](docs/compatibility.md)).

**Status: Nacre is in active daily use and has not yet been released.**

## Install

Arch Linux or CachyOS, x86_64. The installer adds a signed pacman repository and
runs setup as your user.

```sh
bash -c "$(curl -fsSL https://nacre-desktop.github.io/nacre/install-arch.sh)"
```

To read the script before it runs, follow the [step-by-step install](docs/installation.md#install).

Setup asks which compositor to prepare: **Lamella** (everything), **niri** or
**Hyprland** (core shell). Log out and choose the Nacre session at your login
screen. Full steps, updates and uninstall: [docs/installation.md](docs/installation.md).

## Pick a wallpaper

<p align="center"><img src="assets/screenshots/line-to-light.webp" alt="Three wallpaper picks through Strand: Kronii, a festival poster and a fisheye rooftop. Each new picture's subject is drawn in bright lines, then its colors pour in, and the bar takes on the new palette"></p>

Super+W opens Strand, your wallpapers on one line. Moving along it moves only the
strand: the desktop stays as it is until you pick. Pick one with Enter or a click and
Line to light draws the new picture's subject in bright lines, then pours its colors
in, while the bar, frame and panels take on the new palette.

## Performance

<!-- Re-measured at every release (cut step 4b). The numbers live only in this table and the line under it. -->
| Measured | Nacre |
| --- | ---: |
| Memory at idle | ~150 MB |
| Memory after opening and closing every panel | ~180 MB |
| CPU at idle, share of one core over 30 minutes | ~0.06 % |
| CPU while you click through the panels | ~3 % |
| A panel opening, until it is on screen | 15–80 ms |

<sub>Measured on main 7d25e34b6, before the 0.1 release, 6 December 2026: the shell and its daemon together, in a
private nested niri session at 1920×1080 and 60 Hz on a Ryzen 5 7600 desktop, medians of three runs. Memory is PSS
plus GPU memory. CPU is a share of one core; idle is averaged over a 30-minute cycle and is higher in the first
minutes after login. Panel times come from a 60 Hz screen capture, from the open call to the first visible frame.
A side-by-side comparison with Noctalia and Dux Shell follows after the release-build run.</sub>

## A tour

### Your wallpaper, everywhere

<p align="center"><img src="assets/screenshots/tour-strand.webp" width="100%" alt="Strand open over a night sky of floating lanterns: every wallpaper on one curved line, Leaf Spirit in focus, the desktop unchanged"></p>

Strand (Super+W) keeps every wallpaper on one line, pictures and videos alike. The palette Nacre makes
from the one you pick reaches the bar, the panels, the lock screen and your terminal, and GTK and Qt
apps, Chromium, Discord and Spotify can wear it too. Colors previews a dark and a light version in
several styles before you apply one.

<p align="center"><img src="assets/screenshots/tour-colors.webp" width="32%" alt="Nacre Colors comparing four palette styles in light mode over a pastel blossom tree"> <img src="assets/screenshots/tour-lock.webp" width="32%" alt="The Clasp lock screen in pink over a mountain silhouette: a large clock, and the password pearl filling with bullets as you type while the wallpaper sharpens"> <img src="assets/screenshots/tour-apps.webp" width="32%" alt="Kitty showing fastfetch and the terminal colors, beside the Files app, in magenta over a neon graffiti wallpaper"></p>
<p align="center"><sub>Colors comparing palette styles, the lock screen, and kitty and Files in the wallpaper's palette.</sub></p>

### Panels, one key away

<p align="center"><img src="assets/screenshots/tour-dashboard.webp" width="100%" alt="The dashboard in purple over a night garden: the clock, the weather in Kyoto, the calendar, system and the song playing"></p>

The dashboard (Super+D) brings the clock, calendar, weather, system and music together. The control
center (Super+C), the launcher (Super+Space) and the overview (Super+Tab) are one key away too.

<p align="center"><img src="assets/screenshots/tour-control-center.webp" width="32%" alt="The control center in a light palette over floating sky islands: Bluetooth, sound, power mode, quick actions and notifications"> <img src="assets/screenshots/tour-launcher.webp" width="32%" alt="The launcher in teal over sunken ruins, with apps and actions for a short search"> <img src="assets/screenshots/tour-overview.webp" width="32%" alt="The overview over a red and teal festival poster: each workspace with its windows"></p>
<p align="center"><sub>The control center, the launcher and the overview.</sub></p>

### Make it yours

<p align="center"><img src="assets/screenshots/tour-settings.webp" width="32%" alt="Nacre Settings over an autumn gate: the sidebar of pages and the top bar's modules, each with an orange switch"> <img src="assets/screenshots/tour-widgets.webp" width="32%" alt="Pearl widgets over a leafy garden: system stats on the left, and the clock, weather, the song playing and the calendar stacked on the right"> <img src="assets/screenshots/tour-widgets-app.webp" width="32%" alt="The Nacre Widgets app over a leafy garden: every widget with a preview of its bar and desktop forms"></p>
<p align="center"><sub>Settings at its Top bar page, Pearl widgets on the desktop, and the Widgets app.</sub></p>

Settings keeps every page in one sidebar, with search. Widgets are small Luau plugins: pick them in the
Widgets app, place them on the desktop or the bar, or write your own.

## Keyboard shortcuts

| Do this | Key |
| --- | --- |
| Open the launcher | Super+Space |
| Open a terminal | Super+Enter |
| Pick a wallpaper | Super+W |
| Open the dashboard | Super+D |
| Open the control center | Super+C |
| Open Settings | Super+I |
| Overview of windows and workspaces | Super+Tab |
| See every shortcut | Super+K |
| Close a window | Super+Q |
| Lock | Super+L |

More in [First boot](docs/first-boot.md) and the [keybinding cheat sheet](docs/keybindings.md).

## Documentation

- [Installation](docs/installation.md), [First boot](docs/first-boot.md), [Keybindings](docs/keybindings.md)
- [Theming from a wallpaper](docs/theming.md), [App theming](docs/app-theming.md)
- [Widgets and Settings](docs/widgets-and-settings.md), [Configuration and profiles](docs/configuration.md)
- [Detachable panels](docs/detachable-panels.md), [Optional AI and Brain](docs/optional-apps.md)
- [Troubleshooting](docs/troubleshooting.md), [Recovery](docs/recovery.md), [Compositor compatibility](docs/compatibility.md)
- Developers: [architecture](docs/architecture/foundation.md), [build the shell](docs/development/product-shell-build.md), [CI](docs/development/ci.md), [specs](docs/specs/README.md)

## The family

<table>
<tr>
<td align="center" width="20%"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/branding/nacre-dark.svg"><img src="assets/branding/nacre-light.svg" width="56" alt="Nacre icon"></picture><br><b>Nacre</b><br><sub>the desktop: bar, launcher, panels, settings</sub></td>
<td align="center" width="20%"><a href="https://github.com/nacre-desktop/lamella"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/branding/lamella-dark.svg"><img src="assets/branding/lamella-light.svg" width="56" alt="Lamella icon"></picture><br><b>Lamella</b></a><br><sub>the compositor: windows, workspaces, stacks</sub></td>
<td align="center" width="20%"><a href="https://github.com/nacre-desktop/bead"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/branding/bead-dark.svg"><img src="assets/branding/bead-light.svg" width="56" alt="Bead icon"></picture><br><b>Bead</b></a><br><sub>the framework its interface is built with</sub></td>
<td align="center" width="20%"><a href="https://github.com/nacre-desktop/orient"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/branding/orient-dark.svg"><img src="assets/branding/orient-light.svg" width="56" alt="Orient icon"></picture><br><b>Orient</b></a><br><sub>the engine that turns a wallpaper into a palette</sub></td>
<td align="center" width="20%"><a href="https://github.com/nacre-desktop/clasp"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/branding/clasp-dark.svg"><img src="assets/branding/clasp-light.svg" width="56" alt="Clasp icon"></picture><br><b>Clasp</b></a><br><sub>the lock and login screen</sub></td>
</tr>
</table>

Lamella is a fork of [niri](https://github.com/niri-wm/niri). Each project also works without the others.

<details>
<summary>Repository layout</summary>

| Path | Contents |
| --- | --- |
| `crates/`, `shell/` | Native shell, daemon, shared contracts and Luau product views. |
| `nacre/` | CLI, desktop integration, session tools and the SDDM greeter theme. |
| `config/` | Shipped app configs and install profiles; installed `~/.config/<app>` paths stay unchanged. |
| `ai/`, `brain/`, `bin/` | Optional assistant and knowledge tools, plus installed command entrypoints. |
| `assets/`, `protocol/` | Product art and protocol licensing. |
| `tools/`, `packaging/`, `.github/` | Development checks, installers, package recipes and CI. |
| `deps/`, `vendor/` | Pinned Orient source and vendored dependencies. |
| `docs/` | Guides, architecture and short evidence summaries; see [N0159](docs/specs/0159-root-tidy.md). |

</details>

<details>
<summary>Wallpaper credits</summary>

The wallpapers in these pictures belong to their artists and are not part of Nacre;
Nacre's packages ship only freely licensed wallpapers.

- Crimson Operator: [Hiroki Ree](https://www.pixiv.net/users/17341759)
- Sunken Ruins: [晓風](https://www.pixiv.net/artworks/100223491)
- Fire Lantern Festival: artist unknown, [via motionbgs](https://motionbgs.com/fire-lantern-festival)
- Kronii, Lock and Load: [Yog](https://www.pixiv.net/en/artworks/135508854)
- Fisheye Rooftop: [Tanaka Hirotaka](https://x.com/tanakahirotaka)
- Night garden through the window (Genshin Impact): [Lifeline (matched by eye)](https://www.pixiv.net/en/artworks/106403528)
- Star Trails (Frieren): [晓盆友 (渣z)](https://www.pixiv.net/en/artworks/106379857)
- Autumn Gate Sun: [Shuu Illust](https://twitter.com/shuu_Illust/status/1876965799279366201)
- Mirror (Green Aquarium Room): [Lifeline](https://www.pixiv.net/en/artworks/80440526)
- Kitsune Festival Poster: [Akiakane (per wallhaven tag)](https://wallhaven.cc/w/vgvezm)
- Neon Jinx (Arcane): artist unknown, [via motionbgs](https://motionbgs.com/neon-jinx-arcane)
- Lantern Sky: [Y_Y](https://www.pixiv.net/artworks/73634202)
- Leaf Spirit Garden: artist unknown, [via lofter](https://bpdqhbs.lofter.com/post/309690_2b9d45feb)
- Yae Miko: [Shade of a Cat (matched by eye)](https://www.pixiv.net/en/artworks/99049667)
- Sky Islands: [Nintendo, Tears of the Kingdom key art](https://www.nintendo.com/us/store/products/the-legend-of-zelda-tears-of-the-kingdom-switch/)
- Pastel Bloom Tree: [防人](https://www.pixiv.net/artworks/97312103)

</details>

## License

Nacre is GPL-3.0-only ([LICENSE](LICENSE)). `nacre-protocol` is MIT OR
Apache-2.0 so other shells can talk to the daemon. Vendored components retain
their own license notices.
