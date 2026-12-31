# Arch packages

One package base builds `nacre` (core), `nacre-ai`, `nacre-brain`,
`nacre-session-niri` and `nacre-session-hyprland`. Orient owns
its independent `orient` package; do not bundle Orient into Nacre.
The tested exact engine revision/version is in `dependencies.lock.json`.
Development Arch snapshots use `0.1.0devN.rCOUNT.gREVISION`, with an increasing
Git commit count so pacman recognizes each tested update. These sort below the
corresponding stable `0.1.0`; Python uses
`0.1.0.devN` and Git tags use `v0.1.0-dev.N`.

`packaging/packages.json` is the authoritative distro package-name mapping.
`packaging/sessions.json` declares compositor adapters, dependency groups and
login entries; setup and package staging use that same registry. A new backend
adds its integration module and dependency group here, plus plan/apply/rollback
and installed-runtime tests. A new OS adds a package-manager adapter without
putting distro-specific transactions into session integration code.
`recipe.py` renders a conventional PKGBUILD with explicit dependency arrays;
edit the mapping, regenerate and review the recipe rather than maintaining
several lists. Native integrations are compiled by `build.py`, using Arch
compiler/linker flags. Fonts are pinned makepkg sources with checksums and
license notices. `stage.py` installs below `$pkgdir/usr`, plus two `/etc` drop-ins
(`backup=` files, so local edits survive): UPower's critical-battery backstop and
GeoClue's `nacre-timezone` entry. `usr/share/polkit-1/rules.d/60-nacre-timezone.rules`
lets wheel in an active local session set the time zone without a prompt. There
is no checked-in PKGBUILD; render one with `recipe.py --output`. No package hook
writes to a user's home, starts services or downloads accounts/models.

The core build also compiles `nacre-shell`, `bead-wallpaper-video` and
`nacre-wallpaper-decode` from the Nacre Cargo workspace with `--locked -j2`,
using `CARGO_TARGET_DIR` when set. The package `check()` runs the locked Rust
format, warning-denied Clippy, workspace and trace tests, no-default/all-feature
checks, a debug shell build, pinned Luau 0.742 checks, moved product proofs,
video smoke, Python suites and package staging checks. The native and Python
product check modes use the same checker as desktop CI; the Python run is not
duplicated in the package recipe.
Cargo fetches the Bead framework at the full revision pinned in Nacre's
manifest. The output `artifacts/ui-shell/` bundle contains `bin/` with all
three executables and the matching `shell/` tree. The package stages it under
`/usr/lib/nacre/ui-shell/`. Setup stages a matched immutable user copy and
Bead service drop-in; the normal update activates it and health-checks it.
The fallback recovers a previously healthy Bead copy. If every copy fails,
the shell stops and the journal gives a recovery command. `/usr/bin/nacre-shell`
remains the shared Nacre control dispatcher.

Shared code is under `/usr/share/nacre`, native app-scoped modules under
`/usr/lib/nacre`, and fonts under `/usr/share/fonts/nacre`. Setup deploys private
configuration/wrappers plus references to shared code through `configure.py`
and the existing `releases.py` snapshot/rollback owner. Reference palette and
lock assets seed only missing user files; later palette changes are preserved.
Setup does not run source checks, provision a virtual environment or invoke
source/native installers. Source contributors retain `install.sh`. The installed
acceptance test checks the private three-binary bundle, matching `shell/`, the
product and Commissioner OFL notices, and confirms `/usr/bin/nacre-shell` remains the
Nacre control wrapper rather than the Bead executable.

The palette CLI is native: `/usr/bin/nacre_shell` dispatches through the packaged
bridge to `/usr/lib/nacre/nacre-helper`. Its read-only assets remain under
`/usr/share/nacre`; no Python palette wheel or runtime venv is installed. The
Python SDK remains a developer reference for source checks. Remaining Python
helpers and Brain still require Python/Pillow. Declare the native renderer's
Fontconfig, FreeType, Raqm, JPEG, Little CMS and SVG libraries directly rather
than relying on those Python dependencies to pull them in. Embedded Orient and
Pillow-derived code notices accompany the helper in `/usr/share/licenses/nacre`.
Offline build seeds use the candidate helper with a private HOME/XDG environment
and disconnected D-Bus addresses. Setup retires only recorded legacy palette
symlinks, preserving foreign files and the existing snapshot/rollback boundary.

`nacre-daemon` and `nacrectl` are native aliases of that same helper. Package
setup records their private links in its runtime manifest and stages the user
socket/service templates. It creates no enablement links, starts no units and
does not activate the daemon. Foundation live installation and activation are
separate approval steps; the socket's `[Install]` section only describes a future
explicit enable action. Private links and templates use normal rollback and
foreign-file preservation checks.

## Prepare a candidate

Commit and push the reviewed source first. Generate a recipe in a separate,
empty build directory pinned to that exact commit (not a moving main branch):

```sh
python packaging/arch/recipe.py --revision HEAD --output /tmp/nacre-build/PKGBUILD
cd /tmp/nacre-build
makepkg --printsrcinfo > .SRCINFO
namcap PKGBUILD
```

Git sources are fixed commits; the Orient submodule is initialized from the
separately fetched exact pin with file transport enabled only for that command.
`SKIP` is used only for the fixed VCS sources; font assets have SHA-256 checksums.
Checks include the repository's lint/format/tests, the SDDM greeter QML and Brain JavaScript.

## Clean chroot and fresh-user proof

Follow the Arch [clean-chroot guide](https://wiki.archlinux.org/title/DeveloperWiki:Building_in_a_clean_chroot)
and [packaging guidelines](https://wiki.archlinux.org/title/Arch_package_guidelines).
Use stock Arch repositories, not a maintainer's personalized pacman config:

```sh
sudo pacman -S --needed devtools namcap
sudo mkdir -p /var/tmp/nacre-chroot
sudo mkarchroot -C /usr/share/devtools/pacman.conf.d/extra.conf \
  /var/tmp/nacre-chroot/root base-devel
# Build Orient in its owner's package directory first, then:
makechrootpkg -c -r /var/tmp/nacre-chroot \
  -I /path/to/orient-0.1.0dev5-1-x86_64.pkg.tar.zst
namcap PKGBUILD ./*.pkg.tar.zst
```

Record exact commits, package hashes and check summaries in the release
validation record, following this [clean-chroot checklist](#clean-chroot-and-fresh-user-proof).
Review every namcap diagnostic. Installed acceptance checks both native palette
and independent Orient identities against the engine lock, runs a real native
image/text render, and verifies that the developer SDK is absent.

Use a separate VM or disposable chroot with **runtime packages only**, a fresh
ordinary user, no provider credentials and no inherited desktop configuration.
As that user, run setup `--plan`, then `--yes`; verify keyboard/profile, executable
wrappers, runtime references, service units and `nacre status`. Repeat setup,
change a seeded palette and confirm it remains unchanged; create a conflicting
managed edit and confirm setup refuses it. Verify rollback and injected apply
failure through tests. Check that gcc, npm and Ruff are absent from the runtime
root. The reproducible all-component smoke test is
`python /path/to/packaging/arch/test-installed.py --compositor niri`, copied into the runtime root
and run as a fresh `nacre-package-test*` user. It refuses existing Nacre config
or credential directories. Repeat with separate users for `hyprland` and `both`;
the package workflow performs all three in a runtime-only Arch image. Test the terminal wizard through a real TTY too;
confirm cancellation creates no configuration, then confirm apply. Cold-login graphical validation needs a VM/Wayland session and is a
separate gate; headless configuration success is not proof of desktop rendering.
`test-vm.py` runs the [fresh-Arch VM gate](../../docs/specs/0401-fresh-arch-vm-gate.md) for one tier against package archives or a repository root, recording stage times and a screenshot.

## Tested development publication

`Pinned Arch packages` runs after successful Source CI for the latest main
revision. Its default Core build fetches the independently released, signed
Orient archive, verifies its source/version/recipe against Nacre's lock, and
injects it into a clean stock-Arch chroot. No replacement Orient archive is
rebuilt under that version. A manual `use_released_orient=false` run is available
for dependency development; that run cannot publish to the binary repository.
The Niri fork remains a separately built compositor package. The optional
`nacre-session-nacre-niri` split is a dependency bundle for Nacre's setup/launch
support; the compositor package owns the sole public Wayland entry. Core also
ships a managed UWSM desktop template under `/usr/share/nacre/uwsm` that launches
the compositor package's session wrapper, so it works with source-installed Nacre.
Packaged installs can also launch via `nacre session nacre-niri`; this split does
not create a duplicate login chooser entry.

`Publish tested Arch repository` admits only successful package runs from this
repository's main branch and requires passing Source CI for the exact compiled
source. It checks archive recipe digests, split versions and all three installed
setup proofs. Signing uses a separate ephemeral GnuPG home and only the Actions
signing subkey. Package and database signatures are required by the public
installer. Source checks, namespace probes and installed tests are not optional.

Before publication, the delivery job installs Core through the signed pacman
database in a disposable Arch environment. Niri is initially absent; setup must
install its dependencies, validate configuration, preserve a plain Niri fixture
and succeed on repeat setup. This checks package-manager behavior as well as
archive contents. Hardware login/unlock/display/screen-sharing acceptance is
still separate from this headless proof.

nacre-niri and Clasp keep their version while their pins stay, but every build
produces different bytes. When the recipe and dependencies are unchanged, the
snapshot carries the archive that is already public; any other rebuild under a
published version is refused.

Passing snapshots publish immutable GitHub preview assets and an atomic Pages
repository. The database selects the current versions; previous package files
are retained to allow downloads already in progress to finish. The immutable
assets include exact PKGBUILD/`.SRCINFO` bytes (the latter is served as
`SRCINFO`), package checksums/signatures and source receipt. For the first
`2ef96744` release only, rename GitHub's `default.SRCINFO` download to `.SRCINFO`
before checking its `PACKAGE-SHA256SUMS`. Release tags
record publication state on `main`; signed `release.json` identifies the exact
compiled source and successful build. This lets the standard workflow token
publish a tested older source snapshot without permission to modify workflows.
Use `PACKAGE-SHA256SUMS` for the files in that release; the site's
`SHA256SUMS` additionally covers its database and retained archives. The public
installation/update path is in [the installation guide](../../docs/installation.md).
The first signed preview is published at the package index. Installed-runtime
checks cover all three session selections; real desktop hardware acceptance
remains separate.

To validate a cut manually:

```sh
gh workflow run arch-packages.yml --repo nacre-desktop/nacre --ref main \
  -f component=core -f use_released_orient=true
# Recovery only: promote the SAME successful, source-checked package run.
gh workflow run publish-arch.yml --repo nacre-desktop/nacre --ref main -f run_id=RUN_ID
```

An existing package version cannot be replaced with different archive bytes.
Publication rejects older cuts, mismatched recipes, a different Orient engine,
missing runtime proofs and foreign/fork workflow runs. Repair a failed check and
produce a new tested cut instead of changing signature or sandbox policy.

## Signing maintenance

The pinned public key/fingerprint are in `packaging/keys`; bootstrap has the same
fingerprint, checked by a regression test. Back up the certification key and
revocation certificate in a secure offline/OS key store. GitHub receives only an
expiring signing subkey as `ARCH_REPO_SIGNING_KEY`, never the certification key.
It is a secret of the `arch-signing` environment, which only main can use, so
each publication waits for the owner's approval.
No key values belong in commands, logs or Git history.

Track signing-subkey and certificate expiry. `nacre` depends on `nacre-keyring`,
which ships `packaging/keys/nacre-repo.asc` as a pacman keyring and runs
`pacman-key --populate nacre` on every install/upgrade, so a renewed public key
reaches installed systems through an ordinary update. Publication refuses a
signing subkey that expires within 90 days. The renewal runbook is
[spec 0412](../../docs/specs/0412-keyring-package.md). A
primary-key change also requires a deliberately reviewed bootstrap fingerprint
change and trust transition. Revocation/recovery must not disable pacman
signature checks. Stable-channel promotion and AUR publication are separate
maintainer actions; this workflow currently publishes development previews.

## AUR publishing — maintainer action only

No AUR repository is created or pushed by this task. After clean-chroot and
fresh-user/desktop checks pass:

1. Confirm the `nacre` package-base name is available and agree the release pin
   with Orient's maintainer. Publish its tested dependency first.
2. Use the maintainer's own AUR account and SSH key. Follow the
   [AUR submission guide](https://wiki.archlinux.org/title/AUR_submission_guidelines).
3. Regenerate the release PKGBUILD from the tagged, tested source revision.
   Review the dependency versions and source hashes. Build again in a clean
   chroot if any source or dependency changed.
4. Clone `ssh://aur@aur.archlinux.org/nacre.git` into a separate directory.
   Copy only PKGBUILD and `nacre-keyring.install` (written beside it by
   `recipe.py`); there are no patches. Run `makepkg --printsrcinfo > .SRCINFO` there.
5. Run `namcap PKGBUILD` and inspect `.SRCINFO`, then commit and push those two
   files to the AUR. The single package base exposes all of its split packages.
   Do not push package binaries, caches, private profiles or build artifacts.
6. For compiler-free end-user installs, separately distribute tested signed
   binaries through an Arch repository or release artifacts. AUR submission
   alone still asks users/AUR helpers to build packages.

AUR registration is currently paused. Binary distribution can proceed independently
through a signed pacman repository. Never copy another account's authentication
to publish.

## Tier 1 nacre-niri

The niri component builds `nacre-niri` from the exact fork revision pinned in
`packaging/arch/niri/recipe.py`. It stages the fork's own `packaging/arch/PKGBUILD`
and its session wrapper/desktop file, setting only its supported `_commit`
override. There is no separate Nacre compositor recipe or hover patch.

```sh
python packaging/arch/niri/recipe.py --output /tmp/nacre-niri-build/PKGBUILD
cd /tmp/nacre-niri-build
makepkg --printsrcinfo > .SRCINFO
extra-x86_64-build
namcap PKGBUILD ./*.pkg.tar.zst
```

The fork installs `/usr/bin/nacre-niri` beside stock `/usr/bin/niri` and depends
on stock `niri>=26.04`; it neither provides nor conflicts with `niri`. Setup
recommends `nacre-niri` with `nacre-session-nacre-niri`. Stock Niri and Hyprland
remain selectable, including combinations. Native hover/overview metadata comes
from the fork; stock sessions use the existing protocol fallback.

## Namcap diagnostic review

The package workflow gates namcap in the runtime container, after every runtime
package is installed: namcap maps linked libraries to packages through the local
pacman database, so the build container's logs report every library, missing or
not, only as an uninstalled dependency. The job fails on any `E:` line, on
`Dependency … detected and implicitly satisfied but optional (libraries …)` (a
linked library that only an optional package brings, as libpipewire did after
N0407), and on `Referenced library '….so…' is an uninstalled dependency`. The
allowlist is empty; add an exact pattern here and in the workflow only for a
reviewed false positive. `Dependency … detected but optional` stays a warning:
the Dolphin and Thunar style plugins link kconfig, kcolorscheme and gtk3, and
only those optional file managers load them. nacre-debug and the separately
released Orient package are not gated.

The runtime packages must have no unresolved errors. Script/config-launched
programs can be reported as unused dependencies; retain dependencies evidenced
by the installed entry points, Lua config and subprocess calls. Python helpers
under the shared `tools`/`shell-tools` directories use explicit local import paths. These are
not missing distro packages. The Orient imports and CLI are covered by an
installed-package smoke test. The check and benchmark scripts shipped under
`tools/` (`tools/bench`, `tools/wallpaper_video_smoke.py`) import python-dbus,
python-gobject and python-pillow; namcap reports these as dependencies, but no
installed entry point runs those scripts.

`claude_agent_sdk` and `fastembed` belong to optional, separately provisioned
provider/semantic runtimes; package setup does not install providers/models.
Do not silence a genuinely required dependency as an optional feature.

With Arch's default debug option, makepkg also emits `nacre-debug`. Namcap can
flag its build-ID symlinks to native modules shipped in `nacre`, because those
runtime files are outside the debug archive. Verify both packages installed
together and resolve every link in the combined root. The three runtime
packages are the user installation path; keep Arch's debug generation enabled.

## Installation verification details

Shared package templates must remain readable by fresh users (0644 for files,
0755 for directories and executables). Verify managed file and symlink ownership
before snapshot/apply. Rollback restores private files and runtime references;
pacman-owned references remain system links rather than copied private runtimes.
A package downgrade needs the previous archives as well as setup rollback.

Native Qt checks need a private 0700 `XDG_RUNTIME_DIR`. Run graphical chroot checks
serially and close stdin for non-interactive suites; a competing display or an
unanswered failure prompt is not a test result. Archive extraction and nested
rendering do not replace runtime-only fresh-user and cold-login validation.
