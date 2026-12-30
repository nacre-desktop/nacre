#!/usr/bin/env python3
"""Stage system packages and private deployment templates under DESTDIR."""

import argparse
import json
import importlib.util
import shutil
from pathlib import Path


def default_seeds(defaults):
    """Files a first login gets once, relative to the home folder; later changes are the user's."""
    # Judge the path inside the defaults only: AUR helpers build under ~/.cache.
    files = [p.relative_to(defaults) for p in defaults.rglob("*") if p.is_file()]
    return [p for p in files if ".cache" not in p.parts or "lock-ready" in p.parts]


def stage(root, destination, component, build):
    sessions = json.loads((root / "packaging/sessions.json").read_text())
    if component not in {
        "core",
        "ai",
        "brain",
        "keyring",
        *("session-" + name for name in sessions),
    }:
        raise ValueError("Unknown package component: " + component)
    shared = destination / "usr/share/nacre"
    deploy = shared / "deployment" / component

    def copy(source, target):
        target.parent.mkdir(parents=True, exist_ok=True)
        if source.is_dir():
            shutil.copytree(
                source,
                target,
                dirs_exist_ok=True,
                ignore=shutil.ignore_patterns(
                    "tests", "fuzz", "__pycache__", "*.pyc", "nacre-helper"
                ),
            )
        else:
            shutil.copy2(source, target)
            target.chmod(0o755 if source.stat().st_mode & 0o111 else 0o644)

    state_spec = importlib.util.spec_from_file_location(
        "stage_state", root / "nacre/shell-tools/nacre_state.py"
    )
    state = importlib.util.module_from_spec(state_spec)
    state_spec.loader.exec_module(state)

    def text(relative, body, executable=False):
        target = deploy / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        entry = state.schema(target)
        if entry and not target.exists():
            target.write_bytes(state._encode(json.loads(body), entry))
        elif not state.write_text_if_managed(
            target, body, mode=0o755 if executable else 0o644
        ):
            target.write_text(body)
        target.chmod(0o755 if executable else 0o644)

    def commands(pattern):
        """Public /usr/bin links plus private ~/.local/bin wrappers."""
        for source in (root / "bin").glob(pattern):
            copy(source, shared / "bin" / source.name)
            public = destination / "usr/bin" / source.name
            public.parent.mkdir(parents=True, exist_ok=True)
            public.symlink_to("../share/nacre/bin/" + source.name)
            text(
                ".local/bin/" + source.name,
                f'#!/bin/sh\nexec /usr/share/nacre/bin/{source.name} "$@"\n',
                True,
            )

    tools = root / "nacre/shell-tools"
    if component == "core":
        stage_ui_shell(
            build / "ui-shell",
            destination / "usr/lib/nacre/ui-shell",
            root,
            root / "crates/nacre-shell/assets/fonts/Commissioner-OFL.txt",
        )
        for vendor in ("fontconfig", "system-tray"):
            copy(
                root / "vendor" / vendor / "LICENSE",
                destination
                / "usr/share/licenses/nacre/ui-shell"
                / (vendor + "-LICENSE"),
            )
        for name in (
            "config/hypr",
            "config/kitty",
            "config/fish",
            "config/fastfetch",
            "config/niri",
            "config/uwsm",
            "tools",
            "config/profiles",
            "packaging/packages.json",
            "packaging/sessions.json",
            "VERSION",
            "nacre/shell-tools",
            # Root-owned theme sources for login.install_theme (security review B1/B2).
            "nacre/login",
        ):
            copy(root / name, shared / name)
        # Preserve the documented managed-session template path across upgrades.
        session_templates = shared / "uwsm/sessions"
        session_templates.mkdir(parents=True)
        (session_templates / "nacre-niri-managed.desktop").symlink_to(
            "../../config/uwsm/sessions/nacre-niri-managed.desktop"
        )
        (shared / "package.json.installed").write_text(
            json.dumps(
                {
                    "version": (root / "VERSION").read_text().strip(),
                    "revision": (build / "revision").read_text().strip(),
                    "orient": json.loads((root / "dependencies.lock.json").read_text())[
                        "orient"
                    ],
                    "vendor_user_units": True,
                    "compositors": list(sessions),
                }
            )
            + "\n"
        )
        copy(build / "native/nacre-helper", destination / "usr/lib/nacre/nacre-helper")
        helper_reference = shared / "nacre/shell-tools/nacre-helper"
        helper_reference.symlink_to("../../../../lib/nacre/nacre-helper")
        for name in ("nacre-daemon", "nacrectl"):
            public = destination / "usr/bin" / name
            public.parent.mkdir(parents=True, exist_ok=True)
            public.symlink_to("../lib/nacre/nacre-helper")
        for name in (
            "nacre-app",
            "nacre-settings",
            "nacre-colors",
            "nacre-welcome",
            "nacre-terminal-logo",
            "nacre-terminal",
            "xdg-open",
        ):
            copy(root / "bin" / name, shared / "bin" / name)
            public = destination / "usr/bin" / name
            public.parent.mkdir(parents=True, exist_ok=True)
            if name != "xdg-open":
                public.symlink_to("../share/nacre/bin/" + name)
        for source in (root / "nacre/desktop").glob("*.desktop"):
            if "brain" not in source.name and "ai" not in source.name:
                copy(source, shared / "nacre/desktop" / source.name)
        for name, source in (("nacre-shell", "control.sh"), ("nacre-menu", "menu.sh")):
            copy(tools / source, deploy / ".local/bin" / name)
            public = destination / "usr/bin" / name
            public.parent.mkdir(parents=True, exist_ok=True)
            public.symlink_to("../share/nacre/nacre/shell-tools/" + source)
        text(
            ".local/bin/nacre",
            '#!/bin/sh\nexec python3 /usr/share/nacre/tools/releases.py "$@"\n',
            True,
        )
        copy(deploy / ".local/bin/nacre", destination / "usr/bin/nacre")
        palette_cli = shared / "bin/nacre_shell"
        palette_cli.write_text(
            "#!/bin/sh\n"
            "export NACRE_HELPER_BINARY=/usr/lib/nacre/nacre-helper\n"
            "export NACRE_HELPER_TOOLS=/usr/share/nacre/nacre/shell-tools\n"
            'exec /usr/share/nacre/nacre/shell-tools/cli-bridge.sh "$@"\n'
        )
        palette_cli.chmod(0o755)
        (destination / "usr/bin/nacre_shell").symlink_to(
            "../share/nacre/bin/nacre_shell"
        )
        for name in ("nacre-shell", "nacre-niri-widths"):
            copy(
                tools / (name + ".service"),
                destination / "usr/lib/systemd/user" / (name + ".service"),
            )
        # Ship manual-only vendor units. Enabling/starting the socket
        # is a separate owner-approved action, never a package/setup side effect.
        for name in ("nacre-daemon.socket", "nacre-daemon.service"):
            copy(tools / name, destination / "usr/lib/systemd/user" / name)
        copy(
            tools / "cli-bridge.sh",
            deploy / ".local/share/nacre/shell/bin/nacre_shell",
        )
        for name in ("shortcuts.lua", "cli.json"):
            copy(tools / name, deploy / ".config/nacre" / name)
        text(
            ".config/rofi/config.rasi",
            '@import "@NACRE_HOME@/.config/nacre/rofi.rasi"\n',
        )
        for service, command in (
            (
                "Notifications",
                "/usr/bin/systemctl --user start nacre-daemon.service\nSystemdService=nacre-daemon.service",
            ),
            ("FileManager1", "@NACRE_HOME@/.local/bin/nacre-shell dolphin --daemon"),
        ):
            text(
                f".local/share/dbus-1/services/org.freedesktop.{service}.service",
                f"[D-BUS Service]\nName=org.freedesktop.{service}\nExec={command}\n",
            )
        text(
            ".config/systemd/user/hypridle.service.d/nacre.conf",
            "[Service]\nExecStartPre=/usr/bin/python3 %h/.local/share/nacre/shell/tools/idle-policy.py\n",
        )
        seeds = default_seeds(build / "defaults")
        for relative in seeds:
            source = build / "defaults" / relative
            target = deploy / relative
            copy(source, target)
            if source.suffix not in (".png", ".jpg", ".webp"):
                try:
                    target.write_text(
                        source.read_text()
                        .replace(str(build / "defaults"), "@NACRE_HOME@")
                        .replace(str(root), "/usr/share/nacre")
                    )
                except UnicodeDecodeError:
                    pass
        # First-login defaults are private seeds, never re-applied over choices.
        text(
            ".local/state/nacre/wallpaper/last.txt",
            "/usr/share/nacre/nacre/shell-tools/demo-wallpapers/jellyfish.jpg\n",
        )
        text(
            ".config/nacre/launcher.json",
            json.dumps(
                {
                    "favorites": [
                        "nacre-welcome",
                        "nacre-settings",
                        "nacre-colors",
                        "nacre-ai",
                        "nacre-brain",
                        "nacre-terminal",
                        "org.kde.dolphin",
                    ],
                    "hidden": [],
                }
            )
            + "\n",
        )
        text(".local/state/nacre/defaults.json", '{"launcher":1}\n')
        terminal = ".config/nacre/terminal/"
        text(
            terminal + "kitty.conf",
            (root / "config/kitty/kitty.conf").read_text()
            # Fish is optional: greet with it when installed, else the login shell.
            + "\nshell sh -c 'command -v fish >/dev/null && exec fish --init-command "
            + '"source \\"$HOME/.config/nacre/terminal/greeting.fish\\""; '
            + 'exec "${SHELL:-/bin/sh}" -l\'\n',
        )
        copy(root / "config/kitty/greeting.fish", deploy / terminal / "greeting.fish")
        copy(
            root / "config/fastfetch/system-age.sh", deploy / terminal / "system-age.sh"
        )
        text(
            terminal + "fastfetch.jsonc",
            (root / "config/fastfetch/config.jsonc")
            .read_text()
            .replace(
                "$HOME/.config/fastfetch/system-age.sh",
                "$HOME/.config/nacre/terminal/system-age.sh",
            ),
        )
        (shared / "seed-paths.json").write_text(
            json.dumps(
                [str(relative) for relative in seeds]
                + [
                    ".local/state/nacre/wallpaper/last.txt",
                    ".config/nacre/launcher.json",
                    ".local/state/nacre/defaults.json",
                ]
            )
        )
        for name in ("LICENSE-Orient", "LICENSE-Pillow"):
            copy(
                root / "crates/nacre-helper" / name,
                destination / "usr/share/licenses/nacre" / name,
            )
        for name, source in (
            ("NOTICE-Orient", "NOTICE"),
            ("libjpeg-turbo-LICENSE.md", "third-party/libjpeg-turbo-LICENSE.md"),
        ):
            copy(
                root / "deps/orient" / source,
                destination / "usr/share/licenses/nacre" / name,
            )
        for name in ("dolphin-style", "thunar-style"):
            copy(build / "native" / name, destination / "usr/lib/nacre" / name)
        # UPower's backstop while Nacre is not running: a clean power-off at 3 %,
        # never a suspend that dies asleep (Nacre warns and powers off at 5 % first).
        upower = destination / "etc/UPower/UPower.conf.d/60-nacre-critical.conf"
        upower.parent.mkdir(parents=True)
        upower.write_text(
            "[UPower]\nCriticalPowerAction=PowerOff\n"
            "PercentageCritical=5\nPercentageAction=3\n"
        )
        upower.chmod(0o644)
        # Travel time zone: the user daemon sets the zone itself from a GeoClue fix.
        for path, text in (
            (
                "usr/share/polkit-1/rules.d/60-nacre-timezone.rules",
                "// Nacre's travel time zone sets the zone without a password prompt, only for\n"
                "// those who could pass that prompt anyway: wheel, in an active local session.\n"
                "polkit.addRule(function (action, subject) {\n"
                '    if (action.id == "org.freedesktop.timedate1.set-timezone" &&\n'
                '        subject.local && subject.active && subject.isInGroup("wheel")) {\n'
                "        return polkit.Result.YES;\n"
                "    }\n"
                "});\n",
            ),
            (
                # GeoClue refuses an app it has no entry for when no agent runs (Nacre runs none).
                "etc/geoclue/conf.d/90-nacre-timezone.conf",
                "[nacre-timezone]\nallowed=true\nsystem=true\nusers=\n",
            ),
        ):
            target = destination / path
            target.parent.mkdir(parents=True)
            target.write_text(text)
            target.chmod(0o644)
        for source in (build / "fonts").glob("*.ttf"):
            copy(source, destination / "usr/share/fonts/nacre" / source.name)
        for source in (build / "fonts").glob("*.txt"):
            copy(source, destination / "usr/share/licenses/nacre" / source.name)
        copy(
            tools / "emoji-LICENSE.txt",
            destination / "usr/share/licenses/nacre/emoji-LICENSE.txt",
        )
    elif component.startswith("session-"):
        name = component.removeprefix("session-")
        if name != "nacre-niri":
            desktop_name = (
                "nacre-session-niri.desktop"
                if name == "niri"
                else "nacre-" + name + ".desktop"
            )
            copy(
                root / sessions[name]["desktop"],
                destination / "usr/share/wayland-sessions" / desktop_name,
            )
    elif component == "keyring":
        # pacman-key --populate nacre re-imports this on every upgrade (key renewal).
        keys = root / "packaging/keys"
        keyrings = destination / "usr/share/pacman/keyrings"
        copy(keys / "nacre-repo.asc", keyrings / "nacre.gpg")
        fingerprint = (keys / "nacre-repo.fingerprint").read_text().strip()
        (keyrings / "nacre-trusted").write_text(fingerprint + ":4:\n")
        (keyrings / "nacre-revoked").write_text("")
    elif component == "ai":
        # Brain templates belong to nacre-brain, avoiding split-package conflicts.
        copy(root / "ai", shared / "ai")
        shutil.rmtree(shared / "ai/brain")
        application = shared / "runtime/ai"
        application.mkdir(parents=True)
        (application / "ai").symlink_to("../../ai")
        (application / "bin").symlink_to("../../bin")
        commands("nacre-ai*")
        for name in ("nacre-ai.desktop", "nacre-ai-chat.desktop"):
            copy(root / "nacre/desktop" / name, shared / "nacre/desktop" / name)
    else:
        copy(root / "brain", shared / "brain")
        copy(root / "ai/brain", shared / "brain/templates")
        copy(root / "ai/brain", shared / "ai/brain")
        commands("nacre-brain*")
        copy(root / "brain/launch.sh", deploy / ".local/bin/nacre-brain-ui")
        (destination / "usr/bin/nacre-brain-ui").symlink_to(
            "../share/nacre/brain/launch.sh"
        )
        copy(
            root / "brain/brain.service",
            deploy / ".config/systemd/user/nacre-brain.service",
        )
        for source in (root / "ai/systemd").glob("nacre-brain-*"):
            copy(source, deploy / ".config/systemd/user" / source.name)
        copy(
            root / "nacre/desktop/nacre-brain.desktop",
            shared / "nacre/desktop/nacre-brain.desktop",
        )
    for command in (deploy / ".local/bin").glob("*"):
        if not command.stat().st_mode & 0o111:
            raise PermissionError(f"Command is not executable: {command.name}")
    copy(
        root / "LICENSE",
        destination
        / "usr/share/licenses"
        / ("nacre" if component == "core" else "nacre-" + component)
        / "LICENSE",
    )
    if component == "core":
        copy(
            root / "docs/research/launcher-engine-notice.md",
            destination / "usr/share/licenses/nacre/launcher-engine-notice.md",
        )


def stage_ui_shell(bundle, destination, product_root, embedded_notice):
    """Install the matched Bead UI bundle and its required license notices."""
    names = ("nacre-shell", "bead-wallpaper-video", "nacre-wallpaper-decode")
    for name in names:
        source = bundle / "bin" / name
        if not source.is_file():
            raise FileNotFoundError(f"Missing UI shell binary: {source}")
        target = destination / "bin" / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
        target.chmod(0o755)
    shell = bundle / "shell"
    if not (shell / "palette.json").is_file() or not (shell / "bar").is_dir():
        raise FileNotFoundError(f"Incomplete matching shell tree: {shell}")
    staged_shell = destination / "shell"
    shutil.copytree(shell, staged_shell, dirs_exist_ok=True)
    for path in (staged_shell, *staged_shell.rglob("*")):
        if path.is_dir():
            path.chmod(0o755)
        elif path.is_file():
            path.chmod(0o755 if path.stat().st_mode & 0o111 else 0o644)
    notices = destination.parents[2] / "share/licenses/nacre/ui-shell"
    notices.mkdir(parents=True, exist_ok=True)
    for name, relative in (
        ("LICENSE-MIT", "packaging/licenses/LICENSE-Bead-MIT"),
        ("LICENSE-GPL-3.0", "LICENSE"),
    ):
        source = product_root / relative
        if not source.is_file():
            raise FileNotFoundError(f"Missing product license notice: {source}")
        shutil.copy2(source, notices / name)
    shutil.copy2(embedded_notice, notices / "Commissioner-OFL.txt")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("component")
    parser.add_argument("build", type=Path)
    args = parser.parse_args()
    stage(
        args.root.resolve(),
        args.destination.resolve(),
        args.component,
        args.build.resolve(),
    )
