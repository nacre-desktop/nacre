# Install Nacre

Nacre 0.1.0 is a preview for updated Arch Linux and CachyOS systems. Install it
from the signed binary repository; an AUR helper or source build is not needed.
Kitty is the only required default app. Fish, Fastfetch, Dolphin and other app
integrations are optional extras.

## Install

The installer adds a separate signed pacman repository and installs Nacre and
its Orient engine. It does not replace the Arch or CachyOS repositories: on
CachyOS, dependencies such as niri and Hyprland come from CachyOS's own
repositories. Run it as your ordinary desktop user:

```sh
bash -c "$(curl -fsSL https://nacre-desktop.github.io/nacre/install-arch.sh)"
```

Or save it and read it first:

```sh
sudo pacman -Syu --needed curl gnupg
curl --fail --location https://nacre-desktop.github.io/nacre/install-arch.sh -o /tmp/nacre-install-arch.sh
less /tmp/nacre-install-arch.sh
bash /tmp/nacre-install-arch.sh --plan
bash /tmp/nacre-install-arch.sh
```

`--plan` only shows what will happen. The installer asks for sudo for the key,
the repository and the package transaction, then starts `nacre setup` as you.
It trusts only the signing key with fingerprint
`886CBE272BA30B44DBB55F66714CFAAC876C349E` and requires signed packages and a
signed database. The [package index](https://nacre-desktop.github.io/nacre/)
lists the current release.

Optionally, verify the installer's signature with that key before running it:

```sh
curl --fail --location --output-dir /tmp --remote-name-all https://nacre-desktop.github.io/nacre/{install-arch.sh.sig,nacre-repo.asc}
gpg --dearmor -o /tmp/nacre-repo.gpg /tmp/nacre-repo.asc && gpg --show-keys /tmp/nacre-repo.asc  # must show the fingerprint above
gpgv --keyring /tmp/nacre-repo.gpg /tmp/install-arch.sh.sig /tmp/nacre-install-arch.sh
```

Setup offers three compositor choices:

1. **nacre-niri** — recommended; Nacre's Niri fork with all shell features.
2. **Stock niri** — the core shell, with fork-only features hidden or reduced.
3. **Hyprland** — the core shell, with fork-only features hidden or reduced.

You can prepare more than one session. The setup wizard asks which sessions to
use and whether to enable the optional AI and Brain extras. It keeps an existing
profile and prepares the next login; it does not restart your current desktop.
If you already have your own configuration where Nacre's goes (for example
`~/.config/hypr`, `~/.config/uwsm`, or kitty and fish with those modules), setup
moves those files to a dated backup and lists them at the end; `nacre rollback`
(logged out of the Nacre session) or `nacre uninstall --purge` puts them back.
Your images in `~/Pictures` are never moved. Log out and choose the Nacre session at the login screen: SDDM lists
sessions in a menu, and GDM shows a gear button after you pick your user. Without a login
manager, start it from a TTY with `nacre session nacre-niri`, `nacre session niri`
or `nacre session hyprland`. With SDDM, the login screen keeps its own theme
until you install Nacre's: Settings (Super+I) → Lock & login → Install login
theme. It asks for your password once; other login managers keep their own
look. See the [compositor compatibility table](compatibility.md) before
choosing a tier.

The first setup also offers the optional app integrations. You can add them
later. AI and Brain are optional too; enabling either does not sign in, download
models or create notes.

## Updates

Run:

```sh
nacre update
```

This runs the normal system update, including packages and configured AUR or
Flatpak updates. AUR recipe review is enabled by default; to skip it with paru,
choose **Native package-manager flow** for **AUR recipe review** in
**Settings → About → Advanced**.
After package changes, Nacre shows the private setup plan and asks before
applying it. The bar's Updates item uses the same updater. Review the package
summary and log in again if the compositor or shell needs a restart.

Coming from the 0.1.0dev2 preview: after upgrading, run `nacre update`, then log
out and back in. Until you do, Super+L and the lock before suspend can fail to
lock the screen, because the fixed lock path only applies to a new login.

## Uninstall

Review the removal plan first, then remove Nacre's files and the packages:

```sh
nacre uninstall --plan
nacre uninstall --purge
sudo pacman -Rns $(pacman -Qq | grep -E '^(nacre|clasp$|orient$)')
systemctl --user daemon-reload
```

The plan lists every file that will be removed, restored or kept. Files you
changed stay unless you purge. `--purge` removes Nacre's settings, state and
cache, and the Nacre icons, branding and theme files an older release seeded.
Your AI chats and Brain data stay unless you add `--purge-data`; Brain notes and
your own wallpapers are never removed. The repository entry and its
key stay in pacman's configuration until you remove them.

See [recovery and troubleshooting](recovery.md) if setup or removal reports a
problem.
