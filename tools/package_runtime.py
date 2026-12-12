"""Pacman-owned runtime references; private configuration uses configure.py."""

import json
import importlib
from pathlib import Path
import os
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "nacre/shell-tools"))
_state = importlib.import_module("nacre_state")


def metadata(root):
    return _state.read_json_file(root / "package.json.installed")


CORE_USER_UNITS = tuple(
    Path(".config/systemd/user") / name
    for name in (
        "nacre-shell.service",
        "nacre-niri-widths.service",
        "nacre-daemon.service",
        "nacre-daemon.socket",
    )
)

# Release snapshots include these files so private-file rollback restores the
# prior Bead selection as well as the ordinary package runtime links.
BEAD_UNITS = tuple(
    Path(".config/systemd/user") / name
    for name in (
        "nacre-shell.service.d/60-nacre-ui-shell.conf",
        "nacre-daemon.service.d/60-nacre-ui-shell-daemon.conf",
        "nacre-ui-shell-fallback.service",
        "nacre-qml-windows.service",
    )
)
# Release snapshots copy the journal but only list the Bead copies (~40 MB each):
# installs keep every copy a snapshot's saved drop-in starts.
BEAD_STATE = (Path(".local/state/nacre/ui-shell"),)
BEAD_COPIES = Path(".local/share/nacre/bead")

# Old package-runtime receipt entries retained solely so upgrades can remove
# the two exact links created by the former QML source setup.
LEGACY_QML_LINKS = {
    Path(".local/share/nacre/shell/source"),
    Path(".config/quickshell/nacre"),
}


def prepare_bead(home, root):
    """Prepare the next Bead login; package setup never restarts a live session."""
    from ui_shell_switch import UiShell

    bundle = root.parent.parent / "lib/nacre/ui-shell"
    result = UiShell(
        home,
        home / ".local/state/nacre",
        recovery_router=root / "tools/releases.py",
        environ={"XDG_CONFIG_HOME": str(home / ".config")},
    ).prepare_bead(bundle / "bin/nacre-shell", bundle / "shell")
    from configure import record_modules
    import nacre_modules

    version = Path(result["launcher"]).parent
    written = [
        (path.relative_to(home), False)
        for path in [*version.rglob("*"), *(home / unit for unit in BEAD_UNITS)]
        if path.is_file() and not path.is_symlink()
    ]
    # Copies the install pruned leave the file manifest with their directory.
    bead = BEAD_COPIES
    present = {path.name for path in (home / bead).iterdir()}
    gone = [
        relative
        for relative in nacre_modules.read(home).get("files", {})
        if Path(relative).is_relative_to(bead)
        and Path(relative).relative_to(bead).parts[0] not in present
    ]
    record_modules(home, nacre_modules.resolve(home), {}, written, gone)
    return result


def vendor_units(root):
    marker = root / "package.json.installed"
    return (
        CORE_USER_UNITS
        if marker.is_file() and metadata(root).get("vendor_user_units")
        else ()
    )


def managed_shims(home, root):
    """Nacre's unedited HOME loginctl shims (run only by a source-prepared session) take
    this release's; a hand-made or edited one is never touched."""
    from configure import digest

    manifest = home / ".local/state/nacre/configuration.json"
    known = _state.read_json_file(manifest) if manifest.is_file() else {}
    return {
        Path(relative): root / "config/uwsm/session-bin/loginctl"
        for relative in (
            ".config/uwsm/session-bin/loginctl",
            ".config/uwsm/niri-session-bin/loginctl",  # its place before 2026-12
        )
        if known.get(relative) is not None
        # Never write through a symlinked directory into another tree.
        and (home / relative).resolve() == home.resolve() / relative
        and digest(home / relative) == known[relative]
    }


def legacy_units(home, root, *, apply=False):
    """Retire only regular HOME copies verified by the prior setup receipt."""
    from configure import atomic, digest

    units = vendor_units(root)
    if not units:
        return []
    manifest = home / ".local/state/nacre/configuration.json"
    known = _state.read_json_file(manifest) if manifest.exists() else {}
    package_receipt = home / ".local/state/nacre/package-links.json"
    previously_packaged = package_receipt.is_file()
    removed = []
    for relative in units:
        path = home / relative
        if not path.exists() and not path.is_symlink():
            continue
        if (
            previously_packaged
            and not path.is_symlink()
            and path.is_file()
            and digest(path) == known.get(str(relative))
        ):
            removed.append(path)
            if apply:
                path.unlink()
        elif apply:
            print(
                f"Warning: local user unit preserved: {path}; it shadows the package vendor unit"
            )
    if apply and any(str(unit) in known for unit in units):
        # Retire ownership too: a later HOME copy belongs to the user.
        for unit in units:
            known.pop(str(unit), None)
        atomic(manifest, json.dumps(known, indent=2).encode(), 0o600)
    return removed


def files(root, profile):
    result = {}
    for component in (
        "core",
        *[v for v in ("ai", "brain") if v in profile["components"]],
    ):
        tree = root / "deployment" / component
        for source in tree.rglob("*"):
            if source.is_file():
                result[source.relative_to(tree)] = source
    return result


def presentation_seed(home, common, temporary):
    """A first image needs its palette record too; keep existing private choices."""
    relative = Path(".local/state/nacre/presentation.json")
    if relative not in common or (home / relative).exists():
        return common
    data = _state.read_json_file(common[relative])
    wallpaper = home / ".local/state/nacre/wallpaper/last.txt"
    if wallpaper.is_file():
        path = Path(wallpaper.read_text().strip())
        if path.is_absolute() and path.is_file():
            data["poster"] = str(path)
    scheme = home / ".local/state/nacre/scheme.json"
    if scheme.is_file():
        values = _state.read_json_file(scheme)
        if isinstance(values.get("colours"), dict) and values.get("mode") in (
            "light",
            "dark",
        ):
            data["colours"] = values["colours"]
            data["mode"] = values["mode"]
    source = temporary / "presentation.json"
    source.write_text(json.dumps(data))
    return {**common, relative: source}


def launcher_seed(home, common, temporary):
    from configure import legacy_empty_launcher

    relative = Path(".config/nacre/launcher.json")
    target = home / relative
    if (
        relative not in common
        or not target.exists()
        or not legacy_empty_launcher(relative, target)
    ):
        return common
    data = _state.read_json_file(target)
    defaults = _state.read_json_file(common[relative])
    data["favorites"] = [
        name for name in defaults["favorites"] if name not in data["hidden"]
    ]
    source = temporary / "launcher.json"
    source.write_text(json.dumps(data))
    return {**common, relative: source}


def links(root, profile, compositor="hyprland"):
    values = {
        ".local/share/nacre/shell/tools": root / "nacre/shell-tools",
        ".local/share/nacre/dolphin-style": Path("/usr/lib/nacre/dolphin-style"),
        ".local/share/nacre/thunar-style": Path("/usr/lib/nacre/thunar-style"),
    }
    for name in (
        "nacre-daemon",
        "nacrectl",
        "nacre-app",
        "nacre-settings",
        "nacre-welcome",
        "nacre-desktop-extras",
        "nacre-maintenance",
        "nacre-welcome-state",
    ):
        # Symlink invocation preserves argv0 for the native multi-call binary.
        # Keep these in the runtime manifest: broken template symlinks would be
        # skipped by the deployment file collector before runtime links exist.
        values[f".local/share/nacre/shell/bin/{name}"] = Path("../tools/nacre-helper")
        values[f".local/bin/{name}"] = Path("../share/nacre/shell/bin") / name
    if "brain" in profile["components"]:
        values[".local/share/nacre/brain"] = root / "brain"
        for target in ("nacre-niri.target", "nacre-hyprland.target"):
            values[f".config/systemd/user/{target}.wants/nacre-brain.service"] = Path(
                "../nacre-brain.service"
            )
        for name in ("check", "sync"):
            values[
                f".config/systemd/user/timers.target.wants/nacre-brain-{name}.timer"
            ] = Path(f"../nacre-brain-{name}.timer")
    if "ai" in profile["components"]:
        values[".local/share/nacre/ai/application"] = root / "runtime/ai"
    return {Path(key): value for key, value in values.items()}


def plan(home, root, profile, compositor="hyprland"):
    known_path = home / ".local/state/nacre/package-links.json"
    known = _state.read_json_file(known_path) if known_path.exists() else {}
    permitted = {
        str(path)
        for backend in ("hyprland", "niri")
        for path in links(root, {"components": ["ai", "brain"]}, backend)
    }
    permitted.update(str(path) for path in LEGACY_QML_LINKS)
    # Retire only a legacy palette link recorded in the managed manifest. The
    # usual exact-target checks below still refuse foreign links/directories.
    permitted.add(".local/share/nacre/palette-runtime")
    # Migrate only the exact links recorded by the old globally-enabled setup.
    permitted.update(
        f".config/systemd/user/graphical-session.target.wants/{name}.service"
        for name in (
            "nacre-shell",
            "nacre-session-watch",
            "nacre-power-key",
            "nacre-niri-widths",
            "hypridle",
            "nacre-brain",
        )
    )
    if not isinstance(known, dict) or any(
        key not in permitted or not isinstance(value, str)
        for key, value in known.items()
    ):
        raise ValueError("Invalid package runtime manifest")
    from configure import digest

    copies = home / ".local/state/nacre/configuration.json"
    # Only a packaged setup's receipt proves a copy came from a package.
    packaged = known_path.exists() and copies.exists()
    copies = _state.read_json_file(copies) if packaged else {}
    desired = links(root, profile, compositor)
    changed = []
    for relative, target in desired.items():
        path = home / relative
        if path.is_symlink() and os.readlink(path) == str(target):
            continue
        if path.is_symlink():
            owned = os.readlink(path) == known.get(str(relative))
        else:
            # An older release copied this command here; unedited, it is still Nacre's.
            owned = not path.exists() or (
                path.is_file() and digest(path) == copies.get(str(relative))
            )
        if not owned:
            raise RuntimeError("Local runtime preserved: " + str(path))
        changed.append((relative, target))
    for relative, target in known.items():
        if Path(relative) in desired:
            continue
        path = home / relative
        if path.is_symlink() and os.readlink(path) == target:
            changed.append((Path(relative), None))
        elif path.exists() or path.is_symlink():
            raise RuntimeError("Local runtime preserved: " + str(path))
    return changed


def apply(home, root, profile, compositor="hyprland"):
    prepare_bead(home, root)
    changes = plan(home, root, profile, compositor)
    copies = [
        relative
        for relative, _ in changes
        if (home / relative).is_file() and not (home / relative).is_symlink()
    ]
    for relative, target in changes:
        path = home / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.unlink(missing_ok=True)
        if target is not None:
            pending = path.with_name("." + path.name + ".next")
            pending.unlink(missing_ok=True)
            pending.symlink_to(target)
            os.replace(pending, path)
    from configure import atomic, record_modules
    import nacre_modules

    atomic(
        home / ".local/state/nacre/package-links.json",
        json.dumps(
            {str(k): str(v) for k, v in links(root, profile, compositor).items()}
        ).encode(),
        0o600,
    )
    if copies:  # The links replaced copies; retire their receipts too.
        manifest = home / ".local/state/nacre/configuration.json"
        known = _state.read_json_file(manifest)
        for relative in copies:
            known.pop(str(relative), None)
        atomic(manifest, json.dumps(known, indent=2).encode(), 0o600)
        record_modules(home, nacre_modules.resolve(home), {}, removed=copies)


# What a login needs from setup: launchers, units and D-Bus activation files.
SESSION_FILES = (
    ".local/bin/",
    ".local/share/nacre/shell/bin/",
    ".local/share/dbus-1/services/",
    ".config/systemd/user/",
)
UPGRADE_NOTICE = "Nacre was upgraded; run nacre update to finish."
NOTIFY = (
    "gdbus wait --session --timeout 120 org.freedesktop.Notifications"
    ' && exec notify-send -a Nacre -u critical "$0" "$@"'
)


def repair_session(home, root):
    """First login after a plain package upgrade: let this release's shell start.

    Rewrites only session files the last setup wrote and nobody edited since, then
    activates the packaged shell; `nacre update` does the rest. Once per revision."""
    from configure import atomic, content, digest, wanted_digest

    state = home / ".local/state/nacre"
    current, notice = state / "releases/current.json", state / "releases/upgraded-to"
    try:
        revision = metadata(root)["revision"]
        if (
            # A source deploy's HOME is never repaired, whatever controller runs.
            not (state / "package-links.json").is_file()
            or not current.is_file()
            or _state.read_json_file(current).get("revision") == revision
            or (notice.is_file() and notice.read_text() == revision)
        ):
            return
        atomic(notice, revision.encode(), 0o600)
        import setup

        profile = setup.policy(root).load(home)
        manifest = state / "configuration.json"
        known = _state.read_json_file(manifest)
        for relative, source in files(root, profile).items():
            path, recorded = home / relative, known.get(str(relative))
            if (
                str(relative).startswith(SESSION_FILES)
                and recorded is not None
                and not path.is_symlink()
                and digest(path) == recorded
                and recorded != wanted_digest(source, home)
            ):
                mode = 0o755 if os.access(source, os.X_OK) else 0o644
                atomic(path, content(source, home), mode)
                known[str(relative)] = digest(path)
        atomic(manifest, json.dumps(known, indent=2).encode(), 0o600)
        legacy_units(home, root, apply=True)
        apply(home, root, profile)
    except Exception as error:  # noqa: BLE001 - a failed repair must never block login
        print("nacre session: " + str(error), file=sys.stderr)
    print(UPGRADE_NOTICE, file=sys.stderr)
    # The notification service appears with the session this login starts.
    subprocess.Popen(["sh", "-c", NOTIFY, UPGRADE_NOTICE])
