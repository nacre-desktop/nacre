import importlib.util
import json
import hashlib
import contextlib
import io
import os
import re
import shlex
import shutil
import subprocess
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import MagicMock, patch
from functools import partial

TOOLS = Path(__file__).parents[1]
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(Path(__file__).parent))
import package_runtime
import releases
import setup
import package_niri
import package_managers
import package_hyprland
from test_session_startup import SessionStartupTests


def autostart_key(argv):
    """Drop the uwsm wrapper (scope kept) and per-compositor launcher paths."""
    scope = argv[:5] == ["uwsm", "app", "-t", "scope", "--"]
    rest = (
        argv[5:] if scope else argv[3:] if argv[:3] == ["uwsm", "app", "--"] else argv
    )
    if Path(rest[0]).name == "startup-apps.sh":  # Hyprland wrapper of the helper
        rest = ["nacre-helper", "startup-apps"]
    return scope, tuple([Path(rest[0]).name, *rest[1:]])


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    value = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(value)
    return value


class PackageSetupTests(unittest.TestCase):
    def test_a_refused_config_directory_is_named_with_the_fix(self):
        error = setup._writer.WriterLeaseError("Nacre destination busy or unsafe")
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            config = home / ".config"
            config.mkdir()
            self.assertEqual(setup.refusal(error, home), str(error))
            config.chmod(0o775)
            self.assertEqual(
                setup.refusal(error, home),
                f"{config} is writable by your group or others. Run: chmod go-w {config}",
            )
            # Other errors keep their own text.
            self.assertEqual(setup.refusal(OSError("no"), home), "no")

    def test_a_stopped_bluetooth_service_is_offered_and_never_started_unasked(self):
        with tempfile.TemporaryDirectory() as folder:
            radios, units = Path(folder, "radios"), Path(folder, "units")
            units.mkdir()
            (units / "bluetooth.service").touch()

            def offer(interactive, answer="", active=False, started=True):
                calls = []

                def run(command, check):
                    calls.append(command)
                    good = started if command[0] == "sudo" else active
                    return subprocess.CompletedProcess(command, 0 if good else 1)

                output = io.StringIO()
                with (
                    patch.object(setup.subprocess, "run", run),
                    patch("builtins.input", lambda _: answer),
                    contextlib.redirect_stdout(output),
                ):
                    setup.offer_bluetooth(interactive, radios, units)
                sudo = [call for call in calls if call[0] == "sudo"]
                return sudo, "turned off" in output.getvalue()

            self.assertEqual(offer(True), ([], False), "no Bluetooth radio")
            (radios / "hci0").mkdir(parents=True)
            start = ["sudo", "systemctl", "enable", "--now", "bluetooth.service"]
            self.assertEqual(offer(True), ([start], False))
            self.assertEqual(offer(True, started=False), ([start], True))
            self.assertEqual(offer(True, answer="no"), ([], True))
            self.assertEqual(offer(False), ([], True))
            self.assertEqual(offer(True, active=True), ([], False))

    def test_busy_writer_lease_refuses_before_package_plan_or_capture(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            state = home / "releases"
            config = home / ".config/nacre"
            config.mkdir(parents=True)
            foreign = config / "profile.json"
            foreign.write_bytes(b"owner profile")
            identity = foreign.stat().st_ino
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", state),
                releases._writer.writer_lease(home / ".config/nacre"),
                patch.object(releases, "package_plan") as plan,
                patch.object(releases, "capture") as capture,
            ):
                with self.assertRaises(releases._writer.WriterLeaseError):
                    releases.deploy_package(root, profile, {"layout": "us"}, "hyprland")
            plan.assert_not_called()
            capture.assert_not_called()
            self.assertFalse(list(state.glob("*/release.json")))
            self.assertEqual(foreign.read_bytes(), b"owner profile")
            self.assertEqual(foreign.stat().st_ino, identity)

    def test_initial_wallpaper_record_keeps_private_palette_and_image(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            home = base / "home"
            state = home / ".local/state/nacre"
            state.mkdir(parents=True)
            image = home / "custom.jpg"
            image.write_bytes(b"fixture image")
            (state / "wallpaper").mkdir()
            (state / "wallpaper/last.txt").write_text(str(image))
            (state / "scheme.json").write_text(
                json.dumps({"mode": "light", "colours": {"primary": "#123456"}})
            )
            template = base / "template.json"
            template.write_text(
                json.dumps(
                    {"mode": "dark", "colours": {}, "poster": "/bundled/forest.jpg"}
                )
            )
            relative = Path(".local/state/nacre/presentation.json")
            values = package_runtime.presentation_seed(home, {relative: template}, base)
            seeded = json.loads(values[relative].read_text())
            self.assertEqual(seeded["mode"], "light")
            self.assertEqual(seeded["poster"], str(image))
            self.assertEqual(seeded["colours"], {"primary": "#123456"})
            self.assertFalse((state / "presentation.json").exists())

    def test_empty_preview_launcher_defaults_upgrade_but_cleared_user_favorites_stay(
        self,
    ):
        import configure

        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            relative = Path(".config/nacre/launcher.json")
            source = root / "deployment/core" / relative
            source.write_text('{"favorites":["nacre-terminal.desktop"],"hidden":[]}')
            (root / "seed-paths.json").write_text(json.dumps([str(relative)]))
            target = home / relative
            target.parent.mkdir(parents=True)
            target.write_text('{"favorites":[],"hidden":[]}')
            with patch.object(configure, "selected_profile", return_value=profile):
                configure.apply(home, root, only=[str(relative)])
                self.assertEqual(
                    json.loads(target.read_text())["favorites"],
                    ["nacre-terminal.desktop"],
                )
                marker = home / ".local/state/nacre/defaults.json"
                marker.parent.mkdir(parents=True, exist_ok=True)
                marker.write_text('{"launcher":1}')
                target.write_text('{"favorites":[],"hidden":[],"recent":[],"usage":{}}')
                configure.apply(home, root, only=[str(relative)])
                self.assertEqual(json.loads(target.read_text())["favorites"], [])

    def test_a_command_installed_without_its_permission_to_run_is_repaired(self):
        import configure

        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            relative = Path(".local/bin/nacre-brain-ui")
            source = root / "deployment/core" / relative
            source.parent.mkdir(parents=True, exist_ok=True)
            source.write_text("#!/bin/sh\n")
            source.chmod(0o755)
            target = home / relative
            target.parent.mkdir(parents=True)
            target.write_text("#!/bin/sh\n")
            target.chmod(0o644)
            with patch.object(configure, "selected_profile", return_value=profile):
                configure.apply(home, root, only=[str(relative)])
            self.assertTrue(os.access(target, os.X_OK))

    def fixture(self, folder):
        root = Path(folder) / "usr/share/nacre"
        home = Path(folder) / "home"
        home.mkdir()
        (root / "nacre/shell-tools").mkdir(parents=True)
        (root / "tools").mkdir()
        (root / "tools/releases.py").write_bytes((TOOLS / "releases.py").read_bytes())
        (root / "runtime/palette").mkdir(parents=True)
        bundle = root.parent.parent / "lib/nacre/ui-shell"
        (bundle / "bin").mkdir(parents=True)
        (bundle / "shell/bar").mkdir(parents=True)
        (bundle / "shell/palette.json").write_text("{}")
        for name in ("nacre-shell", "bead-wallpaper-video", "nacre-wallpaper-decode"):
            executable = bundle / "bin" / name
            executable.write_text("#!/bin/sh\nexit 0\n")
            executable.chmod(0o755)
        for name in ("profile-policy.py", "nacre_native_config.py"):
            (root / "nacre/shell-tools" / name).write_bytes(
                (TOOLS.parent / "nacre/shell-tools" / name).read_bytes()
            )
        (root / "tools/configure.py").write_bytes((TOOLS / "configure.py").read_bytes())
        (root / "package.json.installed").write_text(
            json.dumps(
                {"version": "test", "revision": "fixture", "compositors": ["hyprland"]}
            )
        )
        config = root / "deployment/core/.config/nacre/shortcuts.lua"
        config.parent.mkdir(parents=True)
        config.write_text('path="@NACRE_HOME@"\n')
        profile = setup.policy(root).load(home)
        return root, home, profile

    def test_actual_english_and_pseudo_prompts_preserve_setup_values(self):
        import keyboard

        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            private = home / ".config/nacre/profile.json"
            private.parent.mkdir(parents=True)
            private.write_text(json.dumps(profile))
            for name in ("ai", "brain"):
                (root / "deployment" / name).mkdir(parents=True)
            args = setup.argparse.Namespace(
                layout=None,
                variant=None,
                model=None,
                options=None,
                compositor=None,
                profile=None,
                optional=[],
            )
            keyboard_values = {
                "layout": "no",
                "variant": "",
                "model": "pc105",
                "options": "caps:escape",
            }
            results = []
            prompts = []
            for language in ("en", "pseudo"):
                labels = []

                def answer(label, default, captured=labels):
                    captured.append(label)
                    return default

                output = io.StringIO()
                with (
                    patch.dict(os.environ, {"NACRE_LANGUAGE": language}),
                    patch.object(
                        keyboard, "system_keyboard", return_value=keyboard_values.copy()
                    ),
                    patch.object(setup, "ask", side_effect=answer),
                    contextlib.redirect_stdout(output),
                ):
                    results.append(setup.selection(args, root, home, True))
                prompts.append(labels)
                self.assertIn(keyboard_values["layout"], output.getvalue())
            self.assertEqual(results[0], results[1])
            self.assertEqual(results[0][1], keyboard_values)
            self.assertEqual(results[0][2], "hyprland")
            self.assertEqual(
                prompts[0],
                [
                    "Compositor (hyprland)",
                    "Enable AI tools (Nacre AI and Brain)?",
                    "Optional modules, comma-separated (none keeps only the shell and session)",
                ],
            )
            for caption in prompts[1]:
                self.assertTrue(caption.startswith("["), caption)
            for token, caption in [
                ("hyprland", prompts[1][0]),
                ("Nacre AI", prompts[1][1]),
                ("Brain", prompts[1][1]),
            ]:
                self.assertIn(token, caption)
            with patch.dict(os.environ, {"NACRE_LANGUAGE": "en"}):
                self.assertEqual(
                    setup.tr(
                        "setup.prompt.apply",
                        "wrong fallback",
                        {"yes": "yes", "no": "no"},
                    ),
                    "Apply this plan? (yes/no)",
                )
                self.assertEqual(
                    setup.tr(
                        "setup.applied",
                        "wrong fallback",
                        {"release": "/tmp/ROLLBACK_snapshot"},
                    ),
                    "Setup applied. Rollback snapshot: /tmp/ROLLBACK_snapshot",
                )

    def test_plan_keeps_original_english_output_and_never_deploys(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            keyboard_values = {
                "layout": "no",
                "variant": "",
                "model": "",
                "options": "",
            }
            private_path = home / ".config/nacre/FILE_untranslated.json"
            for language in ("en", "pseudo"):
                output = io.StringIO()
                with (
                    patch.dict(os.environ, {"NACRE_LANGUAGE": language}),
                    patch.object(setup, "ROOT", root),
                    patch.object(setup.Path, "home", return_value=home),
                    patch.object(setup.os, "geteuid", return_value=1000),
                    patch.object(
                        setup,
                        "selection",
                        return_value=(profile, keyboard_values, "hyprland"),
                    ),
                    patch.object(
                        setup, "missing_packages", return_value=["PACKAGE_untranslated"]
                    ),
                    patch.object(releases, "package_plan", return_value=[private_path]),
                    patch.object(releases, "deploy_package") as deploy,
                    contextlib.redirect_stdout(output),
                ):
                    self.assertEqual(setup.main(["--plan"]), 0)
                deploy.assert_not_called()
                text = output.getvalue()
                if language == "en":
                    self.assertEqual(
                        text,
                        f"Nacre setup: profile={profile['id']}; compositor=hyprland; components={', '.join(profile['components'])}\nModules: core, session, hypr-config\nKeyboard: {json.dumps(keyboard_values)}\nPrivate file plan:\n  {private_path} [core]\nMissing packages: PACKAGE_untranslated\n",
                    )
                else:
                    for value in (
                        "hyprland",
                        json.dumps(keyboard_values),
                        str(private_path),
                        "PACKAGE_untranslated",
                    ):
                        self.assertIn(value, text)
                self.assertFalse(private_path.exists())

    def test_staged_setup_help_imports_runtime_without_source_pythonpath(self):
        with tempfile.TemporaryDirectory() as folder:
            staged = Path(folder)
            (staged / "tools").mkdir()
            (staged / "nacre/shell-tools").mkdir(parents=True)
            (staged / "nacre/shell-tools/i18n").mkdir(parents=True)
            for source, target in [
                (
                    TOOLS.parent / "nacre/shell-tools/nacre_state.py",
                    staged / "nacre/shell-tools/nacre_state.py",
                ),
                (
                    TOOLS.parent / "nacre/shell-tools/writer_lease.py",
                    staged / "nacre/shell-tools/writer_lease.py",
                ),
                (
                    TOOLS.parent / "nacre/shell-tools/nacre-state-files.json",
                    staged / "nacre/shell-tools/nacre-state-files.json",
                ),
                (TOOLS / "setup.py", staged / "tools/setup.py"),
                (
                    TOOLS.parent / "nacre/shell-tools/nacre_i18n.py",
                    staged / "nacre/shell-tools/nacre_i18n.py",
                ),
                (
                    TOOLS.parent / "nacre/shell-tools/i18n/en.json",
                    staged / "nacre/shell-tools/i18n/en.json",
                ),
            ]:
                target.write_bytes(source.read_bytes())
            environment = {**os.environ, "NACRE_LANGUAGE": "en", "HOME": str(staged)}
            environment.pop("PYTHONPATH", None)
            result = subprocess.run(
                [sys.executable, str(staged / "tools/setup.py"), "--help"],
                env=environment,
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("confirm applying the printed plan", result.stdout)
            self.assertIn("--compositor", result.stdout)

    def test_prepare_bead_drops_pruned_copies_from_the_file_manifest(self):
        import nacre_modules

        with tempfile.TemporaryDirectory() as folder:
            root, home, _ = self.fixture(folder)
            launcher = Path(package_runtime.prepare_bead(home, root)["launcher"])
            gone = str(package_runtime.BEAD_COPIES / ("0" * 32) / "launch")
            state = nacre_modules.read(home)
            state["files"][gone] = dict(
                module=nacre_modules.module_of(gone), original=False
            )
            nacre_modules.write(home, state)
            package_runtime.prepare_bead(home, root)
            files = nacre_modules.read(home)["files"]
            self.assertNotIn(gone, files)
            self.assertIn(str(launcher.relative_to(home)), files)

    def test_apply_is_offline_repeatable_preserves_private_state_and_rolls_back(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            account = home / ".codex/auth.json"
            account.parent.mkdir()
            account.write_text("private fixture")
            foreign_config = Path(folder) / "inherited-config"
            with (
                patch.dict(os.environ, XDG_CONFIG_HOME=str(foreign_config)),
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(releases, "subprocess") as release_processes,
            ):
                record = releases.deploy_package(
                    root,
                    profile,
                    {"layout": "no", "variant": "", "model": "", "options": ""},
                    "hyprland",
                )
                release_processes.run.assert_not_called()
                self.assertIn('"no"', (home / ".config/nacre/keyboard.lua").read_text())
                self.assertIn(
                    str(home), (home / ".config/nacre/shortcuts.lua").read_text()
                )
                self.assertFalse((home / ".config/quickshell/nacre").exists())
                self.assertFalse((home / ".local/share/nacre/shell/source").exists())
                self.assertFalse(foreign_config.exists())
                dropin = home / package_runtime.BEAD_UNITS[0]
                fallback = home / ".config/systemd/user/nacre-ui-shell-fallback.service"
                self.assertIn("/bead/", dropin.read_text())
                self.assertIn("recover-bead --recover", fallback.read_text())
                journals = list(
                    (home / ".local/state/nacre/ui-shell").glob("*/journal.json")
                )
                self.assertTrue(journals)
                # Offline preparation checks the executable; it cannot establish
                # live health or certify the candidate as a recovery copy.
                for journal in journals:
                    self.assertFalse(json.loads(journal.read_text()).get("known_good"))
                self.assertEqual(record["status"], "prepared")
                self.assertFalse(
                    any(".codex" in entry["path"] for entry in record["entries"])
                )
                releases.restore(Path(record["release"]), record)
                release_processes.run.assert_not_called()
                self.assertFalse((home / ".config/nacre/keyboard.lua").exists())
                self.assertFalse((home / ".config/quickshell/nacre").exists())
                self.assertFalse((home / ".local/share/nacre/shell/source").exists())
                self.assertFalse(dropin.exists())
                self.assertFalse(fallback.exists())
                self.assertEqual(account.read_text(), "private fixture")

    def test_an_update_draws_the_icons_again_once_there_is_a_palette(self):
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            helper = home / ".local/share/nacre/shell/tools/nacre-helper"
            scheme = home / ".local/state/nacre/scheme.json"
            for path in (helper, scheme):
                path.parent.mkdir(parents=True)
            helper.write_text('#!/bin/sh\necho "$@" >> "$0.calls"\nexit 1\n')
            helper.chmod(0o755)
            with patch.object(releases, "HOME", home):
                releases.repaint_icons()
                self.assertFalse(Path(f"{helper}.calls").exists())
                scheme.write_text("{}")
                # A failure is reported, and never undoes a good update.
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    releases.repaint_icons()
            self.assertEqual(Path(f"{helper}.calls").read_text(), "branding\n")
            self.assertIn("next wallpaper", output.getvalue())

    def test_update_moves_unedited_nacre_lock_files_to_clasp_only(self):
        shim = Path(".config/uwsm/session-bin/loginctl")
        older = Path(".config/uwsm/niri-session-bin/loginctl")
        idle = Path(".config/hypr/hypridle.conf")
        old = "#!/bin/sh\nexec /usr/bin/hyprlock\n"  # an older release's shim
        trial = "#!/bin/sh\nexec ~/.local/bin/clasp-trial-lock\n"  # hand-made
        # r406's managed Hyprland idle hooks (hypr/hypridle.conf at 51f8ee918490).
        r406 = (
            "# Authentication and suspend hooks are managed; only idle timeouts are private.\n"
            "general {\n    lock_cmd = pidof hyprlock || hyprlock\n"
            "    before_sleep_cmd = loginctl lock-session\n"
            "    after_sleep_cmd = ~/.config/hypr/scripts/hyprctl-lua.sh dpms enable\n"
            "}\nsource = ~/.config/nacre/hypridle.local.conf\n"
        )

        def update(folder, files, receipt):
            """An r406-era Hyprland home; `nacre update` applies this release to it."""
            root, home, profile = self.fixture(folder)
            for relative in (
                "packaging/sessions.json",
                "tools/package_hyprland.py",
                "tools/defaults/hypridle.conf",
                "config/uwsm/session-bin/loginctl",
                "config/hypr/hypridle.conf",
            ):
                (root / relative).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(TOOLS.parent / relative, root / relative)
            for relative, text in files.items():
                (home / relative).parent.mkdir(parents=True, exist_ok=True)
                (home / relative).write_text(text)
                (home / relative).chmod(0o755)
            manifest = home / ".local/state/nacre/configuration.json"
            manifest.parent.mkdir(parents=True)
            manifest.write_text(
                json.dumps(
                    {
                        str(path): hashlib.sha256(text.encode()).hexdigest()
                        for path, text in receipt.items()
                    }
                )
            )
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(releases, "subprocess"),
            ):
                releases.deploy_package(root, profile, {"layout": "us"}, "hyprland")
            return root, home

        # (managed: Nacre wrote it and nobody edited it; recorded: in its manifest.)
        for managed, kept, recorded in ((shim, older, False), (older, shim, True)):
            with (
                self.subTest(managed=str(managed)),
                tempfile.TemporaryDirectory() as folder,
            ):
                receipt = {managed: old, idle: r406}
                if recorded:  # Nacre wrote it once; the trial replaced it since.
                    receipt[kept] = old
                root, home = update(
                    folder, {managed: old, kept: trial, idle: r406}, receipt
                )
                current = (root / "config/uwsm/session-bin/loginctl").read_text()
                self.assertIn("lock.sh", current)
                self.assertEqual((home / managed).read_text(), current)
                self.assertTrue(os.access(home / managed, os.X_OK))
                self.assertEqual((home / kept).read_text(), trial)
                hooks = (home / idle).read_text()
                self.assertIn(
                    "lock_cmd = ~/.local/share/nacre/shell/tools/lock.sh\n", hooks
                )
                self.assertIn("inhibit_sleep = 3\n", hooks)
        # Hand-edited hooks: the update stops before writing anything.
        with tempfile.TemporaryDirectory() as folder:
            edited = r406.replace("pidof hyprlock || hyprlock", "my-lock")
            with self.assertRaisesRegex(RuntimeError, "Local edit preserved"):
                update(folder, {idle: edited}, {idle: r406})
            self.assertEqual((Path(folder) / "home" / idle).read_text(), edited)

    def test_restore_ignores_and_removes_python_bytecode(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(releases, "subprocess") as release_processes,
            ):
                record = releases.deploy_package(
                    root, profile, {"layout": "no"}, "hyprland"
                )
                tools = home / ".local/share/nacre/shell/tools"
                bytecode = tools / "__pycache__/generated.cpython-313.pyc"
                bytecode.parent.mkdir(parents=True, exist_ok=True)
                bytecode.write_bytes(b"generated cache")
                standalone = tools / "generated.pyc"
                standalone.write_bytes(b"generated cache")

                releases.restore(Path(record["release"]), record)

                release_processes.run.assert_not_called()
                self.assertFalse(bytecode.exists())
                self.assertFalse(standalone.exists())

    def test_package_modules_enable_disable_and_uninstall_in_a_temp_home(self):
        import keyboard
        import nacre_modules
        from test_install_modules import snapshot

        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            for relative in (
                ".config/kitty/kitty.conf",
                ".local/bin/xdg-open",
                ".config/hypr/hyprland.lua",
            ):
                source = root / "deployment/core" / relative
                source.parent.mkdir(parents=True, exist_ok=True)
                source.write_text("nacre " + relative + "\n")
            assistant = root / "deployment/ai/.local/bin/nacre-ai-hello"
            assistant.parent.mkdir(parents=True)
            assistant.write_text("assistant\n")
            for directory in (
                ".config/systemd/user",
                ".local/bin",
                ".local/share",
                ".local/state",
            ):
                (home / directory).mkdir(parents=True, exist_ok=True)
            mine = home / ".config/kitty/kitty.conf"
            mine.parent.mkdir()
            mine.write_text("my kitty\n")
            before = snapshot(home)
            layout = {"layout": "us", "variant": "", "model": "", "options": ""}
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(keyboard, "system_keyboard", return_value=layout),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                releases.deploy_package(root, profile, layout, "hyprland")
                # New install: core + session; Hyprland needs its config module.
                self.assertTrue((home / ".config/hypr/hyprland.lua").is_file())
                self.assertFalse((home / ".local/bin/xdg-open").exists())
                self.assertEqual(mine.read_text(), "my kitty\n")
                self.assertEqual(nacre_modules.read(home)["enabled"], ["hypr-config"])
                main = partial(nacre_modules.main, home=home, root=root)
                main(["module", "enable", "theming-kitty", "--yes"])
                self.assertEqual(mine.read_text(), "nacre .config/kitty/kitty.conf\n")
                main(["module", "enable", "xdg-open", "--yes"])
                self.assertTrue((home / ".local/bin/xdg-open").is_file())
                # A later plain setup keeps the chosen modules.
                releases.deploy_package(root, profile, layout, "hyprland")
                self.assertTrue((home / ".local/bin/xdg-open").is_file())
                main(["module", "disable", "theming-kitty", "--yes"])
                self.assertEqual(mine.read_text(), "my kitty\n")
                # AI and Brain switch the profile component and redeploy.
                main(["module", "enable", "ai", "--yes"])
                self.assertTrue((home / ".local/bin/nacre-ai-hello").is_file())
                selected = json.loads((home / ".config/nacre/profile.json").read_text())
                self.assertIn("ai", selected["components"])
                self.assertTrue((home / ".local/bin/xdg-open").is_file())
                main(["module", "disable", "ai", "--yes"])
                self.assertFalse((home / ".local/bin/nacre-ai-hello").exists())
                selected = json.loads((home / ".config/nacre/profile.json").read_text())
                self.assertNotIn("ai", selected["components"])
                main(["uninstall", "--purge", "--yes"])
            self.assertEqual(snapshot(home, skip=("releases",)), before)

    def test_setup_moves_users_own_module_files_aside_and_restores_them(self):
        import nacre_modules
        import stat

        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            demo = root / "nacre/shell-tools/demo-wallpapers"
            demo.mkdir()
            for name in ("forest", "coast"):
                (demo / f"{name}.jpg").write_bytes(f"nacre {name}".encode())
            modes = {
                ".config/hypr/hyprland.lua": 0o640,
                ".config/uwsm/env": 0o600,
                ".config/kitty/kitty.conf": 0o644,
                ".config/fish/conf.d/90-nacre.fish": 0o640,
            }
            for relative in modes:
                source = root / "deployment/core" / relative
                source.parent.mkdir(parents=True, exist_ok=True)
                source.write_text(f"-- nacre {relative}\n")
            mine = {relative: f"-- my own {relative}\n" for relative in modes}
            picture = home / "Pictures/Wallpapers/nacre-forest.jpg"
            picture.parent.mkdir(parents=True)
            picture.write_bytes(b"my own forest photo")
            coast = home / "Pictures/Wallpapers/nacre-coast.jpg"
            layout = {"layout": "us", "variant": "", "model": "", "options": ""}

            def plant(texts):
                for relative, text in texts.items():
                    path = home / relative
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text(text)
                    path.chmod(modes[relative])

            def restored(texts):
                for relative, text in texts.items():
                    path = home / relative
                    self.assertEqual(path.read_text(), text, relative)
                    mode = stat.S_IMODE(path.stat().st_mode)
                    self.assertEqual(mode, modes[relative], relative)
                self.assertEqual(picture.read_bytes(), b"my own forest photo")

            def select(args, _root, _home, interactive):
                args.selected_modules = setup.modules(args, home, interactive)
                return profile, layout, "hyprland"

            def run_setup():
                argv = ["--non-interactive", "--yes"]
                argv += ["--module", "theming-kitty", "--module", "theming-fish"]
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    setup.main(argv)
                return output.getvalue().splitlines()

            def moved_aside(lines, texts):
                heading = (
                    "Moved 4 of your files aside; to restore them, log out and run"
                    " nacre rollback, or run nacre uninstall --purge:"
                )
                self.assertEqual(
                    [line for line in lines if line.startswith("Moved ")], [heading]
                )
                start = lines.index(heading) + 1
                listed = {}
                for line in lines[start : start + 4]:
                    path, saved = line.removeprefix("  ~/").split(" -> ")
                    listed[path] = Path(saved).read_text()
                    self.assertEqual(
                        stat.S_IMODE(Path(saved).stat().st_mode), modes[path]
                    )
                self.assertEqual(listed, texts)
                for relative in modes:
                    self.assertEqual(
                        (home / relative).read_text(), f"-- nacre {relative}\n"
                    )
                # Demo wallpapers only add files; the user's same-named image stays.
                self.assertEqual(picture.read_bytes(), b"my own forest photo")
                self.assertEqual(coast.read_bytes(), b"nacre coast")
                owned = nacre_modules.owned(home)
                self.assertNotIn("Pictures/Wallpapers/nacre-forest.jpg", owned)
                self.assertIn("Pictures/Wallpapers/nacre-coast.jpg", owned)
                self.assertIn("wallpapers", nacre_modules.read(home)["enabled"])

            plant(mine)
            with (
                patch.object(setup, "ROOT", root),
                patch.object(setup.Path, "home", return_value=home),
                patch.object(setup.os, "geteuid", return_value=1000),
                patch.object(setup, "daemon_stopped", contextlib.nullcontext),
                patch.object(setup, "selection", side_effect=select),
                patch.object(setup, "missing_packages", return_value=[]),
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
            ):
                moved_aside(run_setup(), mine)
                # Once Nacre installed a file, a later edit still refuses setup.
                kitty = home / ".config/kitty/kitty.conf"
                kitty.write_text("-- nacre .config/kitty/kitty.conf\n-- edited\n")
                with self.assertRaisesRegex(RuntimeError, "Local edit preserved"):
                    run_setup()
                kitty.write_text("-- nacre .config/kitty/kitty.conf\n")
                current = json.loads((home / "releases/current.json").read_text())
                releases.restore(Path(current["release"]))
                restored(mine)
                edited = {path: text + "-- edited\n" for path, text in mine.items()}
                plant(edited)
                moved_aside(run_setup(), edited)
                # A repeat setup moves nothing and still leaves the user's image alone.
                lines = run_setup()
                self.assertFalse([line for line in lines if line.startswith("Moved ")])
                self.assertNotIn(
                    "Pictures/Wallpapers/nacre-forest.jpg", nacre_modules.owned(home)
                )
                with contextlib.redirect_stdout(io.StringIO()):
                    nacre_modules.main(["uninstall", "--purge", "--yes"], home, root)
                restored(edited)
                self.assertFalse(coast.exists())

    def test_new_install_defaults_to_demo_wallpapers_and_existing_keep_theirs(self):
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            args = setup.argparse.Namespace(modules=[])
            self.assertEqual(setup.modules(args, home, False), ["wallpapers"])
            with (
                patch.object(setup, "ask", return_value="none") as prompt,
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(setup.modules(args, home, True), [])
            self.assertEqual(prompt.call_args.args[1], "wallpapers")
            receipt = home / ".local/state/nacre/configuration.json"
            receipt.parent.mkdir(parents=True)
            receipt.write_text(json.dumps({".local/bin/nacre-app": "0" * 64}))
            self.assertEqual(setup.modules(args, home, False), [])

    def test_package_rollback_retains_system_runtime_reference_and_can_reapply(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
            ):
                releases.deploy_package(root, profile, {"layout": "us"}, "hyprland")
                dropin = home / package_runtime.BEAD_UNITS[0]
                first, copies = dropin.read_text(), home / package_runtime.BEAD_COPIES
                # A second Bead build: the snapshot lists the first copy, not a copy of it.
                (root.parent.parent / "lib/nacre/ui-shell/shell/second").write_text("")
                record = releases.deploy_package(
                    root, profile, {"layout": "us"}, "hyprland"
                )
                self.assertEqual(len(list(copies.iterdir())), 2)
                self.assertNotIn(str(copies), [e["path"] for e in record["entries"]])
                releases.restore(Path(record["release"]), record)
                # The restored drop-in starts the first copy; the second one is gone.
                self.assertEqual(dropin.read_text(), first)
                [version] = copies.iterdir()
                self.assertIn(f"ExecStart={version}/launch start", first)
                self.assertEqual(
                    (home / ".local/share/nacre/shell/tools").resolve(),
                    root / "nacre/shell-tools",
                )
                self.assertFalse(
                    (home / ".local/share/nacre/palette-runtime").is_symlink()
                )
                releases.deploy_package(root, profile, {"layout": "us"}, "hyprland")

    def test_vendor_unit_migration_uses_receipts_and_preserves_local_shadows(self):
        import configure

        for kind, relative in (
            (kind, unit)
            for kind in ("exact", "edited", "unrecorded", "absent", "symlink", "source")
            for unit in package_runtime.CORE_USER_UNITS
        ):
            with (
                self.subTest(kind=kind, unit=relative),
                tempfile.TemporaryDirectory() as folder,
            ):
                root, home, profile = self.fixture(folder)
                marker = root / "package.json.installed"
                metadata = json.loads(marker.read_text())
                metadata["vendor_user_units"] = True
                marker.write_text(json.dumps(metadata))
                target = home / relative
                target.parent.mkdir(parents=True)
                source = root / "legacy.service"
                source.write_bytes(b"previous package unit")
                if kind == "symlink":
                    target.symlink_to(source)
                elif kind != "absent":
                    target.write_bytes(source.read_bytes())
                receipt = home / ".local/state/nacre/configuration.json"
                receipt.parent.mkdir(parents=True)
                receipt.write_text(
                    json.dumps(
                        {str(relative): configure.digest(source)}
                        if kind != "unrecorded"
                        else {}
                    )
                )
                if kind != "source":
                    (receipt.parent / "package-links.json").write_text("{}")
                if kind == "edited":
                    target.write_bytes(b"local edit")
                with (
                    patch.object(releases, "HOME", home),
                    patch.object(releases, "STATE", home / "releases"),
                    patch.object(releases, "subprocess") as processes,
                    contextlib.redirect_stdout(io.StringIO()) as output,
                ):
                    plan = releases.package_plan(
                        root, profile, keyboard={"layout": "us"}
                    )
                    self.assertEqual(target in plan, kind == "exact")
                    record = releases.deploy_package(
                        root, profile, {"layout": "us"}, "hyprland"
                    )
                    releases.deploy_package(root, profile, {"layout": "us"}, "hyprland")
                    processes.run.assert_not_called()
                self.assertNotIn(str(relative), json.loads(receipt.read_text()))
                preserved = kind in ("edited", "unrecorded", "symlink", "source")
                self.assertEqual(target.exists(), preserved)
                if preserved:
                    self.assertIn(str(target), output.getvalue())
                    self.assertIn("shadows the package vendor unit", output.getvalue())
                else:
                    self.assertNotIn("Warning:", output.getvalue())
                if kind == "exact":
                    target.write_bytes(source.read_bytes())
                    with contextlib.redirect_stdout(io.StringIO()) as warning:
                        package_runtime.legacy_units(home, root, apply=True)
                    self.assertTrue(target.is_file())
                    self.assertIn(str(target), warning.getvalue())
                    target.unlink()
                    with (
                        patch.object(releases, "HOME", home),
                        patch.object(releases, "STATE", home / "releases"),
                        patch.object(releases, "subprocess"),
                    ):
                        releases.restore(Path(record["release"]), record)
                    self.assertEqual(target.read_bytes(), source.read_bytes())

    def test_login_after_plain_upgrade_repairs_only_verified_session_files(self):
        import configure
        import package_sessions

        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            marker = root / "package.json.installed"
            metadata = json.loads(marker.read_text())
            marker.write_text(json.dumps({**metadata, "vendor_user_units": True}))
            launcher = Path(".local/bin/nacre-shell")
            command = Path(".local/bin/nacre-app")
            dbus = Path(".local/share/dbus-1/services")
            dbus /= "org.freedesktop.Notifications.service"
            unit = package_runtime.CORE_USER_UNITS[0]
            receipt = {}
            # The older release's copies, as its setup recorded them.
            for relative in (launcher, dbus, unit, command):
                (home / relative).parent.mkdir(parents=True, exist_ok=True)
                (home / relative).write_text("older " + str(relative))
                receipt[str(relative)] = configure.digest(home / relative)
            for relative in (launcher, dbus):  # Still deployed, with new content.
                (root / "deployment/core" / relative).parent.mkdir(
                    parents=True, exist_ok=True
                )
                (root / "deployment/core" / relative).write_text("current")
            (home / dbus).write_text("user edit")
            state = home / ".local/state/nacre"
            (state / "releases").mkdir(parents=True)
            (state / "configuration.json").write_text(json.dumps(receipt))
            (state / "releases/current.json").write_text('{"revision": "older"}')

            def tree():
                return {
                    p: p.read_bytes() if p.is_file() else os.readlink(p)
                    for p in home.rglob("*")
                    if p.is_file() or p.is_symlink()
                }

            before = tree()
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", state / "releases"),
                patch.object(package_sessions, "start") as start,
                patch.object(package_runtime, "subprocess") as notice,
                contextlib.redirect_stderr(io.StringIO()),
            ):
                releases.start_session(root, "hyprland")  # A source controller.
                self.assertEqual(tree(), before)
                controller = str(root / "tools/releases.py")
                with patch.object(releases, "__file__", controller):
                    # A source deploy's receipt matches too, but it has no links receipt.
                    releases.start_session(root, "hyprland")
                    self.assertEqual(tree(), before)
                    preserved = "Local runtime preserved"
                    with self.assertRaisesRegex(RuntimeError, preserved):
                        package_runtime.plan(home, root, profile)
                    (state / "package-links.json").write_text("{}")  # Packaged.
                    releases.start_session(root, "hyprland")
                    repaired = tree()
                    releases.start_session(root, "hyprland")  # The next login.
                self.assertEqual(tree(), repaired)
            self.assertEqual(start.call_count, 4)
            self.assertEqual(notice.Popen.call_count, 1)
            self.assertIn(package_runtime.UPGRADE_NOTICE, notice.Popen.call_args[0][0])
            self.assertEqual((home / launcher).read_text(), "current")
            self.assertEqual((home / dbus).read_text(), "user edit")
            self.assertFalse((home / unit).exists())  # The vendor unit applies.
            link = "../share/nacre/shell/bin/nacre-app"
            self.assertEqual(os.readlink(home / command), link)
            self.assertTrue((home / package_runtime.BEAD_UNITS[0]).is_file())
            known = json.loads((state / "configuration.json").read_text())
            self.assertEqual(known[str(launcher)], configure.digest(home / launcher))
            self.assertNotIn(str(command), known)

    def test_source_configuration_keeps_home_units(self):
        import configure

        profile = {"components": ["configs", "shell"]}
        with patch.object(configure, "selected_profile", return_value=profile):
            files = configure.files(TOOLS.parent)
        self.assertNotIn(Path(".config/systemd/user/nacre-power-key.service"), files)
        self.assertIn(Path(".config/systemd/user/nacre-niri-widths.service"), files)
        self.assertEqual(package_runtime.vendor_units(TOOLS.parent), ())

    def test_native_aliases_dispatch_without_activation_and_roll_back(self):
        helper = Path(
            os.environ.get(
                "NACRE_HELPER_BINARY", TOOLS.parent / "target/release/nacre-helper"
            )
        )
        self.assertTrue(
            helper.is_file(), "Build the candidate native helper before source checks"
        )
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            shutil.copy2(helper, root / "nacre/shell-tools/nacre-helper")
            metadata = json.loads((root / "package.json.installed").read_text())
            metadata["vendor_user_units"] = True
            (root / "package.json.installed").write_text(json.dumps(metadata))
            units = ("nacre-daemon.socket", "nacre-daemon.service")
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(releases, "subprocess") as processes,
            ):
                record = releases.deploy_package(
                    root, profile, {"layout": "us"}, "hyprland"
                )
                processes.run.assert_not_called()
            manifest = package_runtime._state.read_json_file(
                home / ".local/state/nacre/package-links.json"
            )
            for name in (
                "nacre-daemon",
                "nacrectl",
                "nacre-app",
                "nacre-settings",
                "nacre-welcome",
            ):
                for prefix in (".local/bin", ".local/share/nacre/shell/bin"):
                    relative = Path(prefix) / name
                    self.assertIn(str(relative), manifest)
                    self.assertEqual(
                        (home / relative).resolve(strict=True),
                        root / "nacre/shell-tools/nacre-helper",
                    )
            for name in units:
                self.assertFalse((home / ".config/systemd/user" / name).exists())
            self.assertFalse(
                any(
                    "nacre-daemon" in str(path)
                    for path in package_runtime.links(root, profile)
                    if ".wants/" in str(path)
                )
            )
            before = set(home.rglob("*"))
            environment = {
                **os.environ,
                "HOME": str(home),
                "NACRE_DAEMON_SOCKET": str(home / "absent-runtime/daemon.sock"),
            }
            controller = subprocess.run(
                [str(home / ".local/bin/nacrectl"), "--help"],
                env=environment,
                text=True,
                capture_output=True,
                timeout=5,
            )
            self.assertEqual(controller.returncode, 0, controller.stderr)
            self.assertIn("nacrectl status", controller.stdout)
            # A rejected argument exercises daemon argv0 dispatch without starting
            # a listener, user unit or desktop process.
            daemon = subprocess.run(
                [str(home / ".local/bin/nacre-daemon"), "--package-probe-no-start"],
                env=environment,
                text=True,
                capture_output=True,
                timeout=5,
            )
            self.assertNotEqual(daemon.returncode, 0)
            self.assertIn("Expected nacre-helper daemon", daemon.stderr)
            self.assertEqual(set(home.rglob("*")), before)
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(releases, "subprocess") as processes,
            ):
                releases.restore(Path(record["release"]), record)
                processes.run.assert_not_called()
            for name in ("nacre-daemon", "nacrectl"):
                self.assertFalse((home / ".local/bin" / name).is_symlink())
                self.assertFalse(
                    (home / ".local/share/nacre/shell/bin" / name).is_symlink()
                )
            for name in units:
                self.assertFalse((home / ".config/systemd/user" / name).exists())

    def test_native_aliases_preserve_foreign_files_links_and_directories(self):
        for prefix in (".local/bin", ".local/share/nacre/shell/bin"):
            for kind in ("file", "link", "directory"):
                with (
                    self.subTest(prefix=prefix, kind=kind),
                    tempfile.TemporaryDirectory() as folder,
                ):
                    root, home, profile = self.fixture(folder)
                    path = home / prefix / "nacrectl"
                    path.parent.mkdir(parents=True, exist_ok=True)
                    if kind == "link":
                        path.symlink_to(home / "foreign")
                    elif kind == "directory":
                        path.mkdir()
                        (path / "keep").write_text("personal")
                    else:
                        path.write_text("personal")
                    with self.assertRaisesRegex(
                        RuntimeError, "Local runtime preserved"
                    ):
                        package_runtime.plan(home, root, profile)
                    if kind == "link":
                        self.assertEqual(os.readlink(path), str(home / "foreign"))
                    else:
                        self.assertEqual(
                            (
                                path / "keep" if kind == "directory" else path
                            ).read_text(),
                            "personal",
                        )

    def test_legacy_palette_link_retirement_rolls_back_and_preserves_foreign_data(self):
        for foreign in (None, "link", "directory"):
            with self.subTest(foreign=foreign), tempfile.TemporaryDirectory() as folder:
                root, home, profile = self.fixture(folder)
                relative = Path(".local/share/nacre/palette-runtime")
                path = home / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                target = root / "runtime/palette"
                if foreign == "directory":
                    path.mkdir()
                    (path / "private.txt").write_text("keep")
                else:
                    path.symlink_to(home / "foreign" if foreign else target)
                manifest = home / ".local/state/nacre/package-links.json"
                manifest.parent.mkdir(parents=True)
                manifest.write_text(json.dumps({str(relative): str(target)}))
                before = manifest.read_bytes()
                with (
                    patch.object(releases, "HOME", home),
                    patch.object(releases, "STATE", home / "releases"),
                ):
                    if foreign:
                        with self.assertRaisesRegex(
                            RuntimeError, "Local runtime preserved"
                        ):
                            releases.deploy_package(
                                root, profile, {"layout": "us"}, "hyprland"
                            )
                        self.assertEqual(manifest.read_bytes(), before)
                        if foreign == "directory":
                            self.assertEqual((path / "private.txt").read_text(), "keep")
                        else:
                            self.assertEqual(os.readlink(path), str(home / "foreign"))
                        continue
                    record = releases.deploy_package(
                        root, profile, {"layout": "us"}, "hyprland"
                    )
                    self.assertFalse(path.is_symlink())
                    self.assertNotIn(
                        str(relative), package_runtime._state.read_json_file(manifest)
                    )
                    releases.restore(Path(record["release"]), record)
                    self.assertEqual(os.readlink(path), str(target))
                    self.assertEqual(manifest.read_bytes(), before)
                    releases.deploy_package(root, profile, {"layout": "us"}, "hyprland")
                    self.assertFalse(path.is_symlink())

    def test_failed_apply_restores_keyboard_config_and_runtime(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(
                    package_runtime,
                    "apply",
                    side_effect=RuntimeError("fixture failure"),
                ),
            ):
                with self.assertRaisesRegex(RuntimeError, "fixture failure"):
                    releases.deploy_package(root, profile, {"layout": "de"}, "hyprland")
                self.assertFalse((home / ".config/nacre/shortcuts.lua").exists())
                self.assertFalse((home / ".config/nacre/keyboard.lua").exists())

    def test_local_conflict_is_rejected_before_snapshot_or_write(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            path = home / ".config/nacre/shortcuts.lua"
            path.parent.mkdir(parents=True)
            path.write_text("personal")
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
            ):
                with self.assertRaisesRegex(RuntimeError, "Local edit preserved"):
                    releases.deploy_package(root, profile, {"layout": "us"}, "hyprland")
                self.assertEqual(path.read_text(), "personal")
                self.assertFalse(any((home / "releases").glob("*/release.json")))

    def test_runtime_conflicts_preserve_foreign_and_broken_links(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            path = home / ".local/share/nacre/shell/tools"
            path.parent.mkdir(parents=True)
            path.symlink_to(home / "foreign")
            with self.assertRaisesRegex(RuntimeError, "Local runtime preserved"):
                package_runtime.plan(home, root, profile)
            self.assertTrue(path.is_symlink())

    def test_retire_only_receipt_owned_legacy_qml_links(self):
        for relative in package_runtime.LEGACY_QML_LINKS:
            with (
                self.subTest(relative=relative),
                tempfile.TemporaryDirectory() as folder,
            ):
                root, home, profile = self.fixture(folder)
                target = home / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                target.symlink_to(root / "nacre/shell")
                receipt = home / ".local/state/nacre/package-links.json"
                receipt.parent.mkdir(parents=True, exist_ok=True)
                receipt.write_text(
                    json.dumps({str(relative): str(root / "nacre/shell")})
                )
                self.assertIn(
                    (relative, None), package_runtime.plan(home, root, profile)
                )

        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            relative = Path(".config/quickshell/nacre")
            target = home / relative
            target.parent.mkdir(parents=True)
            target.symlink_to(home / "foreign-qml-config")
            receipt = home / ".local/state/nacre/package-links.json"
            receipt.parent.mkdir(parents=True, exist_ok=True)
            receipt.write_text("{}")
            self.assertNotIn(
                (relative, None), package_runtime.plan(home, root, profile)
            )
            self.assertEqual(os.readlink(target), str(home / "foreign-qml-config"))

    def test_seeded_palette_changes_and_existing_keyboard_survive_repeat_setup(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            seed = root / "deployment/core/.local/state/nacre/scheme.json"
            seed.parent.mkdir(parents=True)
            seed.write_text(json.dumps({"fixture": "initial"}))
            (root / "seed-paths.json").write_text(
                json.dumps([".local/state/nacre/scheme.json"])
            )
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
            ):
                releases.deploy_package(root, profile, {"layout": "no"}, "hyprland")
                (home / ".local/state/nacre/scheme.json").write_text("private palette")
                releases.deploy_package(root, profile, {"layout": "us"}, "hyprland")
                self.assertEqual(
                    (home / ".local/state/nacre/scheme.json").read_text(),
                    "private palette",
                )
                self.assertIn('"no"', (home / ".config/nacre/keyboard.lua").read_text())

    def test_invalid_runtime_manifest_cannot_address_files_outside_managed_paths(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            manifest = home / ".local/state/nacre/package-links.json"
            manifest.parent.mkdir(parents=True)
            manifest.write_text(json.dumps({"/tmp/outside": "/tmp/foreign"}))
            with self.assertRaisesRegex(ValueError, "Invalid package runtime manifest"):
                package_runtime.plan(home, root, profile)

    def test_niri_hidden_until_packaged_setup_contract_is_ready(self):
        with tempfile.TemporaryDirectory() as folder:
            root, _, _ = self.fixture(folder)
            self.assertEqual(setup.supported_compositors(root), ["hyprland"])

    def niri_fixture(self, folder):
        root, home, profile = self.fixture(folder)
        (root / "packaging").mkdir()
        shutil.copy2(
            TOOLS.parent / "packaging/sessions.json",
            root / "packaging/sessions.json",
        )
        (root / "package.json.installed").write_text(
            json.dumps(
                {
                    "revision": "fixture",
                    "compositors": ["hyprland", "niri", "lamella"],
                    "vendor_user_units": True,
                }
            )
        )
        shutil.copy2(TOOLS / "package_niri.py", root / "tools/package_niri.py")
        for name in ("desktop-defaults.json", "nacre_native_compositor.py"):
            shutil.copy2(
                TOOLS.parent / "nacre/shell-tools" / name,
                root / "nacre/shell-tools" / name,
            )
        compiler = load(
            TOOLS.parent / "nacre/shell-tools/nacre_native_config.py",
            "test_setup_native",
        )
        shutil.copy2(compiler._binary(), root / "nacre/shell-tools/nacre-helper")
        shutil.copy2(
            TOOLS.parent / "nacre/shell-tools/compositor-contract.json",
            root / "nacre/shell-tools/compositor-contract.json",
        )
        scheme = root / "deployment/core/.local/state/nacre/scheme.json"
        scheme.parent.mkdir(parents=True)
        shutil.copy2(TOOLS.parent / "nacre/shell-tools/reference-style.json", scheme)
        (root / "seed-paths.json").write_text(
            json.dumps([".local/state/nacre/scheme.json"])
        )
        palette = root / "nacre/shell-tools/compositor_backends/niri/palette.kdl.in"
        palette.parent.mkdir(parents=True)
        shutil.copy2(
            TOOLS.parent / "nacre/shell-tools/compositor_backends/niri/palette.kdl.in",
            palette,
        )
        plain = home / ".config/niri/config.kdl"
        plain.parent.mkdir(parents=True)
        plain.write_text("// Existing CachyOS/Noctalia session\n")
        # Existing source-linked shell preferences must not block a Niri setup.
        fish = home / ".config/fish"
        fish_source = home / "private-fish"
        fish_source.mkdir()
        fish.symlink_to(fish_source)
        (fish / "config.fish").write_text("# Private shell\n")
        return root, home, profile

    def test_niri_package_seeds_a_valid_palette_from_a_scheme_without_vivid_roles(self):
        # Row 88: the packaged scheme predates Orient's vivid roles; the seeded palette.kdl must not keep
        # a raw {{primaryVivid}} (niri then refuses the whole config).
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.niri_fixture(folder)
            scheme = root / "deployment/core/.local/state/nacre/scheme.json"
            data = json.loads(scheme.read_text())
            data["colours"] = {
                k: v for k, v in data["colours"].items() if not k.endswith("Vivid")
            }
            scheme.write_text(json.dumps(data))
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(releases, "subprocess"),
            ):
                releases.deploy_package(root, profile, {"layout": "no"}, "niri")
            palette = (home / ".config/nacre/niri/palette.kdl").read_text()
            self.assertNotIn("{{", palette)
            primary = data["colours"]["primary"].lstrip("#")
            self.assertIn('active-color "#' + primary + '"', palette)

    def test_niri_package_apply_preserves_plain_session_and_can_rollback(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.niri_fixture(folder)
            before = {
                path: path.read_bytes()
                for path in (
                    home / ".config/niri/config.kdl",
                    home / ".config/fish/config.fish",
                )
            }
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
                patch.object(releases, "subprocess") as processes,
            ):
                self.assertEqual(
                    setup.supported_compositors(root),
                    ["lamella", "hyprland", "niri"],
                )
                record = releases.deploy_package(
                    root, profile, {"layout": "no"}, "niri"
                )
                processes.run.assert_not_called()
                self.assertEqual(record["status"], "prepared")
                config = home / ".config/nacre/niri/config.kdl"
                subprocess.run(
                    ["niri", "validate", "-c", str(config)],
                    check=True,
                    capture_output=True,
                )
                self.assertFalse(
                    (
                        home
                        / ".config/systemd/user/graphical-session.target.wants/nacre-shell.service"
                    ).exists()
                )
                self.assertIn(
                    "nacre-shell.service",
                    (home / ".config/systemd/user/nacre-niri.target").read_text(),
                )
                self.assertIn('include "desktop.kdl"', config.read_text())
                self.assertIn('include "palette.kdl"', config.read_text())
                self.assertIn(
                    'layer-rule { match namespace="^(nacre-background|bead-wallpaper|'
                    'bead-wallpaper-video)$"; place-within-backdrop true; }',
                    config.read_text(),
                )
                appearance = (config.parent / "desktop.kdl").read_text()
                self.assertIn("focus-ring { width 3; }", appearance)
                self.assertIn("border { width 3; }", appearance)
                self.assertIn("geometry-corner-radius 10", appearance)
                self.assertIn("prefer-no-csd", appearance)
                self.assertIn(
                    "active-gradient", (config.parent / "palette.kdl").read_text()
                )
                self.assertIn(
                    'spawn-at-startup "systemctl" "--user" "start" "nacre-niri-startup.service"',
                    config.read_text(),
                )
                self.assertIn(
                    'spawn-at-startup "wl-paste" "--watch" '
                    + json.dumps(str(home / ".local/bin/nacre-desktop-extras"))
                    + ' "store"',
                    config.read_text(),
                )
                niri = [
                    shlex.split(line)[1:]
                    for line in config.read_text().splitlines()
                    if line.startswith("spawn-at-startup ")
                ]
                if shutil.which("lua"):
                    # Same session helpers as Hyprland; the only documented
                    # exception is Niri's own service starter.
                    hyprland = SessionStartupTests().commands(str(home))
                    self.assertEqual(
                        sorted(
                            autostart_key(argv)
                            for argv in niri
                            if argv[0] != "systemctl"
                        ),
                        sorted(autostart_key(argv) for argv in hyprland),
                    )
                self.assertEqual(
                    [argv for argv in niri if argv[0] == "systemctl"],
                    [["systemctl", "--user", "start", "nacre-niri-startup.service"]],
                )
                startup = home / ".config/systemd/user/nacre-niri-startup.service"
                self.assertIn("PartOf=graphical-session.target", startup.read_text())
                self.assertIn("After=graphical-session.target", startup.read_text())
                self.assertIn("RemainAfterExit=yes", startup.read_text())
                if shutil.which("systemd-analyze"):
                    runtime = home / "verify-runtime"
                    runtime.mkdir(mode=0o700)
                    verified = subprocess.run(
                        ["systemd-analyze", "--user", "verify", str(startup)],
                        env={
                            **os.environ,
                            "XDG_RUNTIME_DIR": str(runtime),
                            "SYSTEMD_UNIT_PATH": str(startup.parent) + ":",
                        },
                        text=True,
                        capture_output=True,
                    )
                    self.assertEqual(verified.returncode, 0, verified.stderr)
                for path, content in before.items():
                    self.assertEqual(path.read_bytes(), content)
                releases.restore(Path(record["release"]), record)
                self.assertFalse(config.exists())
                for path, content in before.items():
                    self.assertEqual(path.read_bytes(), content)

    def test_both_sessions_prepare_and_repeat_without_taking_over_plain_niri(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.niri_fixture(folder)
            (home / ".config/fish").unlink()
            (root / "packaging").mkdir(exist_ok=True)
            shutil.copy2(
                TOOLS.parent / "packaging/sessions.json",
                root / "packaging/sessions.json",
            )
            shutil.copy2(
                TOOLS / "package_hyprland.py", root / "tools/package_hyprland.py"
            )
            for name, text in {
                "config/hypr/hyprland.lua": "-- fixture\n",
                "config/hypr/conf/autostart.lua": "-- existing startup\n",
                "tools/defaults/hypridle.conf": "general {\n}\n",
            }.items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
            ):
                record = releases.deploy_package(
                    root, profile, {"layout": "no"}, ["niri", "hyprland"]
                )
                self.assertEqual(record["compositors"], ["niri", "hyprland"])
                self.assertIn(
                    "nacre-hyprland.target",
                    (home / ".config/hypr/conf/autostart.lua").read_text(),
                )
                self.assertTrue(
                    (home / ".config/systemd/user/nacre-niri.target").is_file()
                )
                self.assertTrue(
                    (home / ".config/systemd/user/nacre-hyprland.target").is_file()
                )
                for name, wants in (
                    (
                        "hyprland",
                        "nacre-shell.service hypridle.service",
                    ),
                    (
                        "niri",
                        "nacre-shell.service nacre-niri-widths.service nacre-niri-lock.service",
                    ),
                ):
                    target = home / f".config/systemd/user/nacre-{name}.target"
                    self.assertIn("Wants=" + wants + "\n", target.read_text())
                for unit in package_runtime.CORE_USER_UNITS:
                    self.assertFalse((home / unit).exists())
                    self.assertFalse(
                        list(
                            (home / ".config/systemd/user").glob("*.wants/" + unit.name)
                        )
                    )
                self.assertEqual(
                    (home / ".config/niri/config.kdl").read_text(),
                    "// Existing CachyOS/Noctalia session\n",
                )
                releases.deploy_package(
                    root, profile, {"layout": "us"}, ["niri", "hyprland"]
                )
                self.assertIn(
                    '"no"', (home / ".config/nacre/niri/keyboard.kdl").read_text()
                )
                # Preparing only one later must retain the other session's files.
                releases.deploy_package(root, profile, {"layout": "us"}, "niri")
                self.assertTrue((home / ".config/hypr/conf/autostart.lua").is_file())

    def test_niri_empty_preview_appearance_upgrades_and_keeps_saved_choices(self):
        for saved in (None, {"borderSize": 2, "rounding": 7, "shadow": False}):
            with self.subTest(saved=saved), tempfile.TemporaryDirectory() as folder:
                root, home, profile = self.niri_fixture(folder)
                relative = ".config/nacre/niri/desktop.kdl"
                desktop = home / relative
                desktop.parent.mkdir(parents=True)
                desktop.write_text("")
                known = home / ".local/state/nacre/configuration.json"
                known.parent.mkdir(parents=True)
                known.write_text(
                    json.dumps({relative: hashlib.sha256(b"").hexdigest()})
                )
                preferences = home / ".config/nacre/desktop.json"
                if saved is not None:
                    preferences.write_text(json.dumps(saved))
                with (
                    patch.object(releases, "HOME", home),
                    patch.object(releases, "STATE", home / "releases"),
                ):
                    record = releases.deploy_package(
                        root, profile, {"layout": "no"}, "niri"
                    )
                    width, rounding = (3, 10) if saved is None else (2, 7)
                    self.assertIn(
                        f"focus-ring {{ width {width}; }}", desktop.read_text()
                    )
                    self.assertIn(
                        f"geometry-corner-radius {rounding}", desktop.read_text()
                    )
                    chosen = desktop.read_bytes()
                    preferences.write_text('{"borderSize": 4, "rounding": 3}')
                    releases.deploy_package(root, profile, {"layout": "no"}, "niri")
                    self.assertEqual(desktop.read_bytes(), chosen)
                    releases.restore(Path(record["release"]), record)
                    self.assertEqual(desktop.read_text(), "")

    def test_selected_session_dependencies_do_not_force_other_compositors(self):
        with tempfile.TemporaryDirectory() as folder:
            root, _, profile = self.fixture(folder)
            (root / "packaging").mkdir()
            for name in ("packages.json", "sessions.json"):
                shutil.copy2(
                    TOOLS.parent / "packaging" / name, root / "packaging" / name
                )
            with (
                patch.object(setup, "distro", return_value="arch"),
                patch.object(
                    package_managers.Arch, "missing", return_value=[]
                ) as query,
            ):
                setup.missing_packages(root, profile, "niri")
                requested = query.call_args.args[0]
                self.assertIn("nacre-session-niri", requested)
                self.assertIn("niri>=26.04", requested)
                self.assertIn("orient", requested)
                self.assertFalse(any("hyprland" in value for value in requested))
                setup.missing_packages(root, profile, "lamella")
                requested = query.call_args.args[0]
                self.assertIn("nacre-session-lamella", requested)
                self.assertIn("lamella", requested)
                self.assertFalse(
                    any("nacre-session-niri" == value for value in requested)
                )
                setup.missing_packages(root, profile, ["lamella", "niri"])
                requested = query.call_args.args[0]
                self.assertIn("nacre-session-lamella", requested)
                self.assertIn("nacre-session-niri", requested)
                self.assertIn("niri>=26.04", requested)
                setup.missing_packages(root, profile, ["lamella", "hyprland"])
                requested = query.call_args.args[0]
                self.assertIn("nacre-session-lamella", requested)
                self.assertIn("nacre-session-hyprland", requested)
                setup.missing_packages(root, profile, ["hyprland", "niri"])
                self.assertIn("nacre-session-hyprland", query.call_args.args[0])

    def test_dependency_transaction_restarts_setup_with_same_choices(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            (root / "packaging").mkdir()
            (root / "packaging/packages.json").write_text('{"arch":{}}')
            keyboard = {"layout": "no", "variant": "", "model": "", "options": ""}

            def restart(command):
                self.assertIn("--review-selected", command)
                self.assertIn("--yes", command)
                self.assertEqual(
                    command[command.index("--also-compositor") + 1], "hyprland"
                )
                saved = Path(command[command.index("--profile") + 1])
                self.assertEqual(json.loads(saved.read_text()), profile)
                return 0

            with (
                patch.object(setup, "ROOT", root),
                patch.object(setup.Path, "home", return_value=home),
                patch.object(setup.os, "geteuid", return_value=1000),
                patch.object(
                    setup, "selection", return_value=(profile, keyboard, "niri")
                ),
                patch.object(setup, "distro", return_value="arch"),
                patch.object(
                    setup, "missing_packages", return_value=["nacre-session-niri"]
                ),
                patch.object(releases, "package_plan", return_value=[]),
                patch.object(releases, "deploy_package") as deploy,
                patch.object(package_managers.Arch, "install") as install,
                patch.object(setup.subprocess, "call", side_effect=restart),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(
                    setup.main(
                        ["--yes", "--install-deps", "--also-compositor", "hyprland"]
                    ),
                    0,
                )
                install.assert_called_once_with(["nacre-session-niri"])
                deploy.assert_not_called()
                install.reset_mock()
                self.assertEqual(setup.main(["--plan", "--install-deps"]), 0)
                install.assert_not_called()

    def test_niri_configuration_symlink_is_preserved(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.niri_fixture(folder)
            other = home / "other-settings"
            other.mkdir()
            target = home / ".config/nacre/niri"
            target.parent.mkdir(parents=True)
            target.symlink_to(other)
            with patch.object(releases, "HOME", home):
                with self.assertRaisesRegex(RuntimeError, "symlink preserved"):
                    releases.package_plan(root, profile, "niri", {"layout": "no"})
            self.assertTrue(target.is_symlink())
            self.assertEqual(list(other.iterdir()), [])

    def test_setup_detects_current_niri_when_packaged_backend_is_ready(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, _ = self.niri_fixture(folder)
            args = setup.argparse.Namespace(
                layout=None,
                variant=None,
                model=None,
                options=None,
                compositor=None,
                profile=None,
                optional=[],
            )
            with patch.dict(os.environ, {"XDG_CURRENT_DESKTOP": "niri"}):
                self.assertEqual(setup.selection(args, root, home, False)[2], "niri")

    def test_setup_default_prefers_recorded_compositor(self):
        for recorded, desktop, choices, expected in (
            ("lamella", "niri", ["niri", "lamella"], "lamella"),
            (
                ["lamella", "hyprland"],
                "niri",
                ["hyprland", "lamella"],
                "lamella",
            ),
            (["gone", "niri"], "hyprland", ["hyprland", "niri"], "niri"),
            # A setup from before the rename recorded Lamella's old name.
            (["nacre-niri"], "niri", ["lamella", "niri", "hyprland"], "lamella"),
            (None, "niri", ["niri", "lamella"], "niri"),
            ("gone", "niri", ["niri", "lamella"], "niri"),
            ("dangling", "niri", ["niri", "lamella"], "niri"),
        ):
            with (
                self.subTest(recorded=recorded),
                tempfile.TemporaryDirectory() as folder,
            ):
                root, home, _ = self.fixture(folder)
                state = home / "releases"
                if recorded == "dangling":
                    state.mkdir(parents=True, exist_ok=True)
                    (state / "current.json").write_text(
                        json.dumps({"release": str(state / "pruned")})
                    )
                elif recorded:
                    (state / "r1").mkdir(parents=True)
                    (state / "r1/release.json").write_text(
                        json.dumps(
                            {
                                "compositors": recorded
                                if isinstance(recorded, list)
                                else [recorded]
                            }
                        )
                    )
                    (state / "current.json").write_text(
                        json.dumps({"release": str(state / "r1")})
                    )
                args = setup.argparse.Namespace(
                    layout=None,
                    variant=None,
                    model=None,
                    options=None,
                    compositor=None,
                    profile=None,
                    optional=[],
                )
                with (
                    patch.dict(os.environ, {"XDG_CURRENT_DESKTOP": desktop}),
                    patch.object(releases, "STATE", state),
                    patch.object(setup, "supported_compositors", return_value=choices),
                ):
                    self.assertEqual(
                        setup.selection(args, root, home, False)[2], expected
                    )
                    if recorded == ["lamella", "hyprland"]:
                        # Enter at the prompt keeps the second prepared session.
                        self.assertEqual(args.additional_compositors, ["hyprland"])

    def test_normal_wizard_asks_compositors_ai_tools_and_optional_modules(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, _ = self.niri_fixture(folder)
            args = setup.argparse.Namespace(
                layout=None,
                variant=None,
                model=None,
                options=None,
                compositor=None,
                profile=None,
                optional=[],
            )
            with patch.object(
                setup, "ask", side_effect=["niri,hyprland", "yes", "theming-kitty"]
            ) as prompts:
                with contextlib.redirect_stdout(io.StringIO()):
                    profile, _, primary = setup.selection(args, root, home, True)
            self.assertEqual(prompts.call_count, 3)
            # A new install defaults only the demo wallpapers on.
            self.assertEqual(prompts.call_args.args[1], "wallpapers")
            self.assertEqual(args.selected_modules, ["theming-kitty"])
            self.assertEqual(primary, "niri")
            self.assertEqual(args.additional_compositors, ["hyprland"])
            self.assertTrue({"ai", "brain"} <= set(profile["components"]))

    def test_dependencies_check_providers_and_selected_niri_requirements(self):
        with tempfile.TemporaryDirectory() as folder:
            root, _, profile = self.fixture(folder)
            mapping = root / "packaging/packages.json"
            mapping.parent.mkdir()
            mapping.write_text(
                json.dumps(
                    {"arch": {"core": ["hyprland", "uwsm"], "ai": [], "brain": []}}
                )
            )
            with (
                patch.object(setup, "distro", return_value="arch"),
                patch.object(
                    setup.subprocess,
                    "run",
                    return_value=subprocess.CompletedProcess(
                        [], 127, "xdg-desktop-portal-gnome\n", ""
                    ),
                ) as query,
            ):
                self.assertEqual(
                    setup.missing_packages(root, profile, "niri"),
                    ["xdg-desktop-portal-gnome"],
                )
            self.assertEqual(query.call_args.args[0][:2], ["pacman", "-T"])
            self.assertIn("niri", query.call_args.args[0])
            self.assertIn("xwayland-satellite", query.call_args.args[0])

    def test_niri_repeated_setup_preserves_custom_config_and_rejects_managed_drift(
        self,
    ):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.niri_fixture(folder)
            with (
                patch.object(releases, "HOME", home),
                patch.object(releases, "STATE", home / "releases"),
            ):
                releases.deploy_package(root, profile, {"layout": "no"}, "niri")
                custom = home / ".config/nacre/niri/custom.kdl"
                custom.write_text("// My preferences\nlayout { gaps 12; }\n")
                releases.deploy_package(root, profile, {"layout": "us"}, "niri")
                self.assertIn("gaps 12", custom.read_text())
                self.assertIn(
                    'layout "no"',
                    (home / ".config/nacre/niri/keyboard.kdl").read_text(),
                )
                managed = home / ".config/nacre/niri/config.kdl"
                managed.write_text(managed.read_text() + "// Local change\n")
                count = len(list((home / "releases").glob("*/release.json")))
                with self.assertRaisesRegex(RuntimeError, "Local edit preserved"):
                    releases.deploy_package(root, profile, {"layout": "no"}, "niri")
                self.assertEqual(
                    count, len(list((home / "releases").glob("*/release.json")))
                )
                self.assertTrue(managed.read_text().endswith("// Local change\n"))

    def test_invalid_niri_custom_config_is_rejected_before_deployment(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.niri_fixture(folder)
            custom = home / ".config/nacre/niri/custom.kdl"
            custom.parent.mkdir(parents=True)
            custom.write_text("this-is-not-a-niri-setting\n")
            with patch.object(releases, "HOME", home):
                with self.assertRaisesRegex(
                    RuntimeError, "Niri configuration validation failed"
                ):
                    releases.package_plan(root, profile, "niri", {"layout": "no"})
            self.assertFalse((home / ".config/nacre/niri/config.kdl").exists())
            self.assertFalse((home / ".local/state/nacre/package-links.json").exists())

    def test_niri_session_uses_uwsm_with_explicit_config_and_clears_hyprland(self):
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            config_path = home / ".config/nacre/niri/config.kdl"
            config_path.parent.mkdir(parents=True)
            config_path.write_text("// fixture\n")
            with (
                patch.dict(
                    os.environ,
                    {"HYPRLAND_INSTANCE_SIGNATURE": "foreign", "GDK_BACKEND": "x11"},
                ),
                patch.object(package_niri.subprocess, "run") as commands,
                patch.object(package_niri.os, "execvpe") as execute,
            ):
                package_niri.session(home)
            config = str(home / ".config/nacre/niri/config.kdl")
            self.assertEqual(
                commands.call_args_list[0].args[0], ["niri", "validate", "-c", config]
            )
            self.assertEqual(
                commands.call_args_list[1].args[0],
                ["systemctl", "--user", "daemon-reload"],
            )
            command, arguments, environment = execute.call_args.args
            self.assertEqual(command, "uwsm")
            self.assertEqual(
                arguments[7:], ["--", "niri", "--session", "--config", config]
            )
            self.assertEqual(arguments[1:4], ["start", "-g", "-1"])
            self.assertTrue(environment["PATH"].endswith(str(home / ".local/bin")))
            self.assertEqual(environment["NACRE_COMPOSITOR"], "niri")
            for name, value in package_niri.TOOLKIT_ENVIRONMENT.items():
                self.assertEqual(environment[name], value)
            self.assertNotIn("HYPRLAND_INSTANCE_SIGNATURE", environment)
            self.assertNotIn("GDK_BACKEND", environment)
            self.assertTrue(
                environment["PATH"].startswith(
                    str(TOOLS.resolve().parent / "config/uwsm/session-bin") + os.pathsep
                )
            )

    def test_niri_services_start_only_after_environment_is_published(self):
        with patch.object(package_niri.subprocess, "run") as commands:
            package_niri.finalize()
        self.assertEqual(
            commands.call_args_list[0].args[0][:3],
            ["systemctl", "--user", "import-environment"],
        )
        self.assertEqual(
            commands.call_args_list[1].args[0][0], "dbus-update-activation-environment"
        )
        self.assertEqual(
            commands.call_args_list[2].args[0],
            ["systemctl", "--user", "start", "nacre-niri.target"],
        )
        with patch.object(
            package_niri.subprocess,
            "run",
            side_effect=subprocess.CalledProcessError(1, "systemctl"),
        ) as commands:
            with self.assertRaises(subprocess.CalledProcessError):
                package_niri.finalize()
        self.assertEqual(commands.call_count, 1)

    @unittest.skipUnless(
        shutil.which("systemd-notify"), "Systemd notification utility unavailable"
    )
    def test_real_niri_startup_child_without_notify_socket_starts_services(self):
        # Niri deliberately removes NOTIFY_SOCKET from startup children. Model
        # an already-ready compositor, not a mock successful uwsm.finalize call.
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            commands = home / "bin"
            commands.mkdir()
            receipt = home / "startup.json"
            shim = f"""#!{sys.executable}
import json, os, pathlib, sys
path=pathlib.Path(os.environ["STARTUP_RECEIPT"])
events=json.loads(path.read_text()) if path.exists() else []
assert "NOTIFY_SOCKET" not in os.environ
command=pathlib.Path(sys.argv[0]).name
if command == "systemctl" and sys.argv[1:3] == ["--user", "import-environment"]:
    assert "NIRI_SOCKET" in sys.argv and "WAYLAND_DISPLAY" in sys.argv
    assert os.environ["NIRI_SOCKET"] == "/fixture/niri.sock"
    events.append("manager-environment")
elif command == "dbus-update-activation-environment":
    if os.environ.get("FAIL_ACTIVATION"): sys.exit(17)
    assert events == ["manager-environment"]
    events.append("activation-environment")
elif command == "systemctl" and sys.argv[1:] == ["--user", "start", "nacre-niri.target"]:
    assert events == ["manager-environment", "activation-environment"]
    events.append("services-active")
else: sys.exit(23)
path.write_text(json.dumps(events))
"""
            for name in ("systemctl", "dbus-update-activation-environment"):
                path = commands / name
                path.write_text(shim)
                path.chmod(0o755)
            legacy = commands / "uwsm"
            legacy.write_text(
                "#!/bin/sh\nexec "
                + shutil.which("systemd-notify")
                + " READY=1 NOTIFYACCESS=exec\n"
            )
            legacy.chmod(0o755)
            environment = {
                **os.environ,
                "HOME": str(home),
                "PATH": str(commands) + os.pathsep + os.environ["PATH"],
                "STARTUP_RECEIPT": str(receipt),
                "NIRI_SOCKET": "/fixture/niri.sock",
                "WAYLAND_DISPLAY": "wayland-fixture",
            }
            environment.pop("NOTIFY_SOCKET", None)
            old = subprocess.run(
                [str(legacy), "finalize"],
                env=environment,
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertNotEqual(old.returncode, 0)
            self.assertIn("NOTIFY_SOCKET", old.stderr)
            result = subprocess.run(
                [sys.executable, str(TOOLS / "package_niri.py"), "finalize"],
                env=environment,
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(
                json.loads(receipt.read_text()),
                ["manager-environment", "activation-environment", "services-active"],
            )
            receipt.unlink()
            result = subprocess.run(
                [sys.executable, str(TOOLS / "package_niri.py"), "finalize"],
                env={**environment, "FAIL_ACTIVATION": "1"},
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(json.loads(receipt.read_text()), ["manager-environment"])

    def test_hyprland_login_uses_uwsm_and_does_not_inherit_niri_environment(self):
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            with self.assertRaisesRegex(RuntimeError, "Run nacre setup"):
                package_hyprland.session(home)
            config = home / ".config/hypr/hyprland.lua"
            config.parent.mkdir(parents=True)
            config.write_text("-- prepared fixture\n")
            with (
                patch.dict(
                    os.environ, {"NIRI_CONFIG": "foreign", "NIRI_SOCKET": "foreign"}
                ),
                patch.object(package_hyprland.subprocess, "run"),
                patch.object(package_hyprland.os, "execvpe") as execute,
            ):
                package_hyprland.session(home)
            command, arguments, environment = execute.call_args.args
            self.assertEqual(command, "uwsm")
            self.assertEqual(arguments[-1], "hyprland.desktop")
            self.assertEqual(arguments[1:4], ["start", "-g", "-1"])
            self.assertTrue(environment["PATH"].endswith(str(home / ".local/bin")))
            self.assertEqual(environment["NACRE_COMPOSITOR"], "hyprland")
            self.assertNotIn("NIRI_CONFIG", environment)
            self.assertNotIn("NIRI_SOCKET", environment)
            self.assertTrue(
                environment["PATH"].startswith(
                    str(TOOLS.resolve().parent / "config/uwsm/session-bin") + os.pathsep
                )
            )

    def test_distro_alias_mapping_and_unsupported_os(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "os-release"
            path.write_text('ID=cachyos\nID_LIKE="arch"\n')
            self.assertEqual(setup.distro({"arch": {}}, path), "arch")
            path.write_text("ID=unknown\n")
            with self.assertRaises(RuntimeError):
                setup.distro({"arch": {}}, path)

    def test_terminal_optional_choice_can_override_with_flag(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, _ = self.fixture(folder)
            args = setup.argparse.Namespace(
                layout="us",
                variant="",
                model="",
                options="",
                compositor="hyprland",
                profile="installed",
                optional=["ai"],
            )
            with patch.object(setup, "ask", side_effect=["no", "no"]) as ask:
                selected, _, _ = setup.selection(args, root, home, True)
            self.assertEqual(ask.call_args_list[0].args[1], "yes")
            self.assertNotIn("ai", selected["components"])

    def test_selection_retains_existing_assistant_access_preference(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, profile = self.fixture(folder)
            profile["aiFullAccess"] = True
            target = home / ".config/nacre/profile.json"
            target.parent.mkdir(parents=True)
            target.write_text(json.dumps(profile))
            args = setup.argparse.Namespace(
                layout="us",
                variant=None,
                model=None,
                options=None,
                compositor="hyprland",
                profile=None,
                optional=[],
            )
            selected, _, _ = setup.selection(args, root, home, False)
            self.assertTrue(selected["aiFullAccess"])

    def test_optional_component_can_be_selected_before_dependency_install(self):
        with tempfile.TemporaryDirectory() as folder:
            root, home, _ = self.fixture(folder)
            args = setup.argparse.Namespace(
                layout="us",
                variant=None,
                model=None,
                options=None,
                compositor="hyprland",
                profile=None,
                optional=["brain"],
            )
            profile, _, _ = setup.selection(args, root, home, False)
            self.assertIn("brain", profile["components"])


class DaemonStoppedTests(unittest.TestCase):
    def run_with(self, active, body=lambda: None):
        calls = []

        def run(command, check=False, **_):
            verb, unit = command[2], command[-1]
            calls.append((verb, unit))
            code = 0 if verb != "is-active" or unit in active else 3
            return subprocess.CompletedProcess(command, code)

        with patch.object(setup.subprocess, "run", side_effect=run):
            with setup.daemon_stopped():
                calls.append("apply")
                body()
        return calls

    def test_stop_apply_start_order(self):
        both = ("nacre-daemon.socket", "nacre-daemon.service")
        calls = self.run_with(both)
        self.assertEqual(
            [c for c in calls if c[0] != "is-active"],
            [
                ("stop", both[0]),
                ("stop", both[1]),
                "apply",
                ("start", both[0]),
                ("start", both[1]),
            ],
        )

    def test_inactive_units_are_left_alone(self):
        calls = self.run_with(())
        self.assertEqual([c for c in calls if c[0] != "is-active"], ["apply"])

    def test_failed_apply_still_restarts(self):
        def fail():
            raise ValueError("apply")

        seen = []

        def run(command, **_):
            seen.append(command[2])
            return subprocess.CompletedProcess(command, 0)

        with patch.object(setup.subprocess, "run", side_effect=run):
            with self.assertRaises(ValueError), setup.daemon_stopped():
                fail()
        self.assertEqual(seen[-2:], ["start", "start"])

    def test_failed_stop_still_restarts_the_stopped_socket(self):
        seen = []

        def run(command, check=False, **_):
            seen.append((command[2], command[-1]))
            if command[2] == "stop" and command[-1] == "nacre-daemon.service":
                raise subprocess.CalledProcessError(1, command)
            return subprocess.CompletedProcess(command, 0)

        with patch.object(setup.subprocess, "run", side_effect=run):
            with self.assertRaises(subprocess.CalledProcessError):
                with setup.daemon_stopped():
                    self.fail("apply ran without a stopped daemon")
        self.assertIn(("start", "nacre-daemon.socket"), seen)

    def test_restart_failure_is_reported(self):
        def run(command, **_):
            return subprocess.CompletedProcess(
                command, 1 if command[2] == "start" else 0
            )

        with patch.object(setup.subprocess, "run", side_effect=run):
            with self.assertRaisesRegex(RuntimeError, "nacre-daemon.socket"):
                with setup.daemon_stopped():
                    pass

    def test_plan_stops_nothing_and_apply_does(self):
        with tempfile.TemporaryDirectory() as root:
            (Path(root) / "package.json.installed").write_text("{}")
            with (
                patch.object(setup, "daemon_stopped") as stopped,
                patch.object(setup.os, "geteuid", return_value=1000),
                patch.object(setup, "ROOT", Path(root)),
                patch.object(setup, "selection", side_effect=RuntimeError("stop")),
            ):
                with self.assertRaisesRegex(RuntimeError, "stop"):
                    setup.main(["--plan"])
                stopped.assert_not_called()
                with self.assertRaisesRegex(RuntimeError, "stop"):
                    setup.main(["--yes"])
                stopped.assert_called_once()

    def test_daemon_activated_while_waiting_is_stopped_before_deploy(self):
        daemon = {"service": False}

        def run(command, check=False, **_):
            verb, unit = command[2], command[-1]
            service = unit == "nacre-daemon.service"
            if verb == "stop" and service:
                daemon["service"] = False
            elif verb == "start" and service:
                daemon["service"] = True
            active = verb == "is-active" and service and daemon["service"]
            denied = verb == "is-active" and not active
            return subprocess.CompletedProcess(command, 3 if denied else 0)

        def select(args, *_):
            daemon["service"] = True  # D-Bus activation while "Apply this plan?" waits
            return {"id": "p", "components": []}, {}, "hyprland"

        def deploy(*_, **__):
            if daemon["service"]:  # the daemon holds the writer lease
                raise setup._writer.WriterLeaseError("destination busy or unsafe")
            return {"release": "r"}

        with tempfile.TemporaryDirectory() as root:
            (Path(root) / "package.json.installed").write_text("{}")
            with (
                patch.object(setup.subprocess, "run", side_effect=run),
                patch.object(setup.os, "geteuid", return_value=1000),
                patch.object(setup, "ROOT", Path(root)),
                patch.object(setup.Path, "home", return_value=Path(root)),
                patch.object(setup, "selection", side_effect=select),
                patch.object(setup, "missing_packages", return_value=[]),
                patch.object(
                    setup._writer,
                    "writer_lease",
                    lambda *_: contextlib.nullcontext(MagicMock()),
                ),
                patch("nacre_modules.resolve", return_value={}),
                patch.object(releases, "package_plan", return_value=[]),
                patch.object(releases, "deploy_package", side_effect=deploy),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(setup.main(["--non-interactive", "--yes"]), 0)
        self.assertTrue(daemon["service"])  # restored afterwards


class ArchPackageLayoutTests(unittest.TestCase):
    def test_native_palette_recipe_declares_runtime_and_embedded_licenses(self):
        recipe = load(TOOLS.parent / "packaging/arch/recipe.py", "native_arch_recipe")
        rendered = recipe.render(TOOLS.parent, "a" * 40, 12)
        core = rendered.split("package_nacre() {", 1)[1].split("package_nacre-ai()", 1)[
            0
        ]
        for name in (
            "fontconfig",
            "freetype2",
            "libraqm",
            "libjpeg-turbo",
            "lcms2",
        ):
            self.assertIn(
                "'" + name + "'", core.split("depends=", 1)[1].splitlines()[0]
            )
        required = core.split("depends=", 1)[1].splitlines()[0]
        optional = core.split("optdepends=", 1)[1].splitlines()[0]
        self.assertNotIn("'librsvg'", required)
        self.assertIn("'librsvg: SVG image export tools'", optional)
        for name in ("fish", "fastfetch", "dolphin", "kio-extras"):
            self.assertNotIn("'" + name + "'", required)
            self.assertIn("'" + name + ": ", optional)
        self.assertIn("'kitty'", required)
        self.assertIn(
            "'hypridle'", rendered.split("package_nacre-session-niri()", 1)[1]
        )
        for license_id in ("MIT", "MIT-CMU", "BSD-3-Clause", "IJG", "Zlib", "CC0-1.0"):
            self.assertIn(
                "'" + license_id + "'", core.split("license=", 1)[1].splitlines()[0]
            )
        self.assertNotIn("-m installer", rendered)
        self.assertNotIn("--wheel", rendered)
        # Core pulls the keyring so a renewed key rides on every update.
        self.assertIn("'nacre-keyring'", core.split("depends=", 1)[1].splitlines()[0])
        keyring = rendered.split("package_nacre-keyring() {", 1)[1].split("}", 1)[0]
        for line in ("arch=('any')", "depends=()", "install=nacre-keyring.install"):
            self.assertIn("\n  " + line + "\n", keyring)
        self.assertIn(
            "'nacre-keyring'", rendered.split("pkgname=", 1)[1].split("\n")[0]
        )
        self.assertTrue(
            (TOOLS.parent / "packaging/arch/nacre-keyring.install").is_file()
        )

    def test_native_candidate_seeds_palette_and_lock_assets_offline(self):
        build = load(TOOLS.parent / "packaging/arch/build.py", "native_arch_build")
        helper = Path(
            os.environ.get(
                "NACRE_HELPER_BINARY", TOOLS.parent / "target/release/nacre-helper"
            )
        )
        self.assertTrue(
            helper.is_file(), "Build the candidate native helper before source checks"
        )
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder)
            home = base / "defaults"
            foreign = base / "foreign"
            foreign.mkdir()
            with patch.dict(
                os.environ,
                {
                    "HOME": str(foreign),
                    "XDG_CONFIG_HOME": str(foreign),
                    "XDG_STATE_HOME": str(foreign),
                    "NACRE_HELPER_BINARY": "/absent/foreign-helper",
                    "NACRE_HELPER_TOOLS": str(foreign),
                    "NIRI_SOCKET": "/absent/foreign-session",
                },
            ):
                build.seed_defaults(TOOLS.parent.resolve(), home, helper)
            self.assertEqual(list(foreign.iterdir()), [])
            state = package_runtime._state
            colors = state.read_json_file(home / ".local/state/nacre/scheme.json")[
                "colours"
            ]
            presentation = state.read_json_file(
                home / ".local/state/nacre/presentation.json"
            )
            # The seed's own palette, plus the roles the shell needs that it lacks.
            shown = presentation["colours"]
            self.assertEqual(shown, shown | colors)
            self.assertEqual(shown["raised"], colors["surfaceContainer"])
            self.assertTrue((home / ".config/hypr/hyprlock.conf").is_file())
            ready = home / ".cache/nacre/lock-ready"
            self.assertTrue(list(ready.glob("dashboard-*-initial.png")))
            self.assertEqual((ready / "media.txt").stat().st_mode & 0o777, 0o600)
            self.assertFalse((home / ".runtime").exists())

    def test_development_archives_have_monotonic_snapshot_versions(self):
        recipe = load(TOOLS.parent / "packaging/arch/recipe.py", "setup_arch_recipe")
        older = recipe.render(TOOLS.parent, "a" * 40, 11)
        newer = recipe.render(TOOLS.parent, "b" * 40, 12)
        self.assertIn(".r11.gaaaaaaaaaaaa", older)
        self.assertIn(".r12.gbbbbbbbbbbbb", newer)
        self.assertIn("orient=0.1.0dev8", newer)

    def test_public_arch_release_has_no_development_snapshot_suffix(self):
        recipe = load(TOOLS.parent / "packaging/arch/recipe.py", "setup_arch_recipe")
        original_read_text = Path.read_text

        def release_version(path, *args, **kwargs):
            if path == TOOLS.parent / "VERSION":
                return "0.1.0\n"
            return original_read_text(path, *args, **kwargs)

        with patch.object(Path, "read_text", release_version):
            rendered = recipe.render(TOOLS.parent, "a" * 40, 12)
        self.assertIn("pkgver=0.1.0\n", rendered)
        self.assertNotIn(".r12.g", rendered)

    def test_split_packages_have_no_file_collisions_and_ship_native_artifacts(self):
        stage = load(TOOLS.parent / "packaging/arch/stage.py", "test_arch_stage")
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder)
            build = base / "build"
            build.mkdir()
            (build / "revision").write_text("fixture")
            private_default = build / "defaults/.config/kdeglobals"
            private_default.parent.mkdir(parents=True)
            private_default.write_text("fixture palette")
            private_default.chmod(0o600)
            (build / "fonts").mkdir()
            ui_shell = build / "ui-shell"
            ui_bin = ui_shell / "bin"
            ui_bin.mkdir(parents=True)
            for name in (
                "nacre-shell",
                "bead-wallpaper-video",
                "nacre-wallpaper-decode",
            ):
                executable = ui_bin / name
                executable.write_bytes(b"\x7fELFfixture:" + name.encode())
                executable.chmod(0o755)
            (ui_shell / "shell/bar").mkdir(parents=True)
            (ui_shell / "shell/palette.json").write_text("{}\n")
            (ui_shell / "shell/bar/main.luau").write_text("return {}\n")
            for name in (
                "dolphin-style/styles/libnacre-dolphin.so",
                "thunar-style/nacre-thunar-theme.so",
                "nacre-helper",
            ):
                path = build / "native" / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("fixture compiled bytes")
                if name == "nacre-helper":
                    path.chmod(0o755)
            owned = set()
            deployment_owned = set()
            # The /etc drop-ins: UPower's critical-battery backstop and GeoClue's travel time zone entry.
            upower = Path("etc/UPower/UPower.conf.d/60-nacre-critical.conf")
            geoclue = Path("etc/geoclue/conf.d/90-nacre-timezone.conf")
            for component in (
                "core",
                "ai",
                "brain",
                "keyring",
                "session-niri",
                "session-lamella",
                "session-hyprland",
            ):
                destination = base / component
                stage.stage(TOOLS.parent, destination, component, build)
                if component == "core":
                    packaged_configs = destination / "usr/share/nacre/config"
                    self.assertFalse(
                        (destination / "usr/share/nacre/tools/fuzz").exists()
                    )
                    for name in (
                        "fastfetch",
                        "fish",
                        "hypr",
                        "kitty",
                        "niri",
                        "profiles",
                        "uwsm",
                    ):
                        self.assertTrue((packaged_configs / name).is_dir(), name)
                files = {
                    p.relative_to(destination)
                    for p in destination.rglob("*")
                    if p.is_file() or p.is_symlink()
                }
                self.assertFalse(
                    owned & files, f"Split file collision: {owned & files}"
                )
                self.assertTrue(
                    all(
                        path.parts[0] == "usr" or path in (upower, geoclue)
                        for path in files
                    )
                )
                for path in destination.rglob("*"):
                    if path.is_file() and not path.is_symlink():
                        self.assertEqual(path.stat().st_mode & 0o044, 0o044, str(path))
                deployment = destination / "usr/share/nacre/deployment" / component
                deployment_owned |= {
                    p.relative_to(deployment)
                    for p in deployment.rglob("*")
                    if p.is_file()
                }
                owned |= files
            self.assertFalse(
                deployment_owned
                & set(
                    package_runtime.links(TOOLS.parent, {"components": ["ai", "brain"]})
                )
            )
            self.assertIn(
                Path("usr/lib/nacre/dolphin-style/styles/libnacre-dolphin.so"), owned
            )
            self.assertIn(
                Path("usr/lib/nacre/thunar-style/nacre-thunar-theme.so"), owned
            )
            self.assertEqual(
                (base / "core" / upower).read_text(),
                "[UPower]\nCriticalPowerAction=PowerOff\n"
                "PercentageCritical=5\nPercentageAction=3\n",
            )
            self.assertEqual(
                (base / "core" / geoclue).read_text(),
                "[nacre-timezone]\nallowed=true\nsystem=true\nusers=\n",
            )
            # The rule grants set-timezone and nothing else, to wheel in an active local session.
            rule = (
                base / "core/usr/share/polkit-1/rules.d/60-nacre-timezone.rules"
            ).read_text()
            self.assertEqual(
                re.findall(r'action\.id == "([^"]+)"', rule),
                ["org.freedesktop.timedate1.set-timezone"],
            )
            self.assertEqual(rule.count("polkit.Result."), 1)
            for condition in (
                "subject.local",
                "subject.active",
                'subject.isInGroup("wheel")',
            ):
                self.assertIn(condition, rule)
            self.assertNotIn("||", rule)
            self.assertNotIn(Path("usr/bin/orient"), owned)
            self.assertIn(Path("usr/bin/nacre_shell"), owned)
            keyrings = base / "keyring/usr/share/pacman/keyrings"
            keys = TOOLS.parent / "packaging/keys"
            self.assertEqual(
                (keyrings / "nacre.gpg").read_bytes(),
                (keys / "nacre-repo.asc").read_bytes(),
            )
            self.assertEqual(
                (keyrings / "nacre-trusted").read_text(),
                (keys / "nacre-repo.fingerprint").read_text().strip() + ":4:\n",
            )
            self.assertEqual((keyrings / "nacre-revoked").read_text(), "")
            self.assertFalse((base / "core/usr/share/nacre/nacre/shell").exists())
            self.assertFalse(
                (
                    base
                    / "core/usr/share/nacre/deployment/core/.local/share/nacre/shell/bin/qs"
                ).exists()
            )
            private_shell = base / "core/usr/lib/nacre/ui-shell"
            for name in (
                "nacre-shell",
                "bead-wallpaper-video",
                "nacre-wallpaper-decode",
            ):
                relative = Path("usr/lib/nacre/ui-shell/bin") / name
                self.assertIn(relative, owned)
                self.assertEqual(
                    (private_shell / "bin" / name).read_bytes(),
                    b"\x7fELFfixture:" + name.encode(),
                )
                self.assertEqual(
                    (private_shell / "bin" / name).stat().st_mode & 0o777, 0o755
                )
            for relative in (
                Path("usr/lib/nacre/ui-shell/shell/palette.json"),
                Path("usr/lib/nacre/ui-shell/shell/bar/main.luau"),
            ):
                self.assertIn(relative, owned)
            self.assertTrue((private_shell / "shell/bar").is_dir())
            public_wrapper = base / "core/usr/bin/nacre-shell"
            self.assertTrue(public_wrapper.is_symlink())
            wrapper_target = public_wrapper.resolve(strict=True)
            self.assertEqual(
                wrapper_target,
                base / "core/usr/share/nacre/nacre/shell-tools/control.sh",
            )
            self.assertNotEqual(wrapper_target, private_shell / "bin/nacre-shell")
            self.assertIn(Path("usr/share/nacre/nacre/shell-tools/control.sh"), owned)
            for name, source in (
                ("LICENSE-MIT", "packaging/licenses/LICENSE-Bead-MIT"),
                ("LICENSE-GPL-3.0", "LICENSE"),
            ):
                notice = Path("usr/share/licenses/nacre/ui-shell") / name
                self.assertIn(notice, owned)
                self.assertEqual(
                    (base / "core" / notice).read_bytes(),
                    (TOOLS.parent / source).read_bytes(),
                )
            for name in ("nacre-daemon", "nacrectl"):
                relative = Path("usr/bin") / name
                self.assertIn(relative, owned)
                self.assertTrue((base / "core" / relative).is_symlink())
                self.assertEqual(
                    (base / "core" / relative).resolve(strict=True),
                    base / "core/usr/lib/nacre/nacre-helper",
                )
            for unit in package_runtime.CORE_USER_UNITS:
                name = unit.name
                relative = Path("usr/lib/systemd/user") / name
                self.assertIn(relative, owned)
                self.assertNotIn(unit, deployment_owned)
                self.assertEqual(
                    (base / "core" / relative).read_bytes(),
                    (TOOLS.parent / "nacre/shell-tools" / name).read_bytes(),
                )
            for component, name in (("brain", "nacre-brain.service"),):
                self.assertTrue(
                    (
                        base
                        / component
                        / "usr/share/nacre/deployment"
                        / component
                        / ".config/systemd/user"
                        / name
                    ).is_file()
                )
            self.assertFalse(
                any(
                    "nacre-daemon" in str(path) and ".wants/" in str(path)
                    for path in owned | deployment_owned
                )
            )
            self.assertFalse((base / "core/usr/share/nacre/runtime/palette").exists())
            for name in ("LICENSE-Orient", "LICENSE-Pillow"):
                notice = Path("usr/share/licenses/nacre") / name
                self.assertIn(notice, owned)
                self.assertEqual(
                    (base / "core" / notice).read_bytes(),
                    (TOOLS.parent / "crates/nacre-helper" / name).read_bytes(),
                )
            launcher_notice = Path("usr/share/licenses/nacre/launcher-engine-notice.md")
            self.assertIn(launcher_notice, owned)
            self.assertEqual(
                (base / "core" / launcher_notice).read_bytes(),
                (TOOLS.parent / "docs/research/launcher-engine-notice.md").read_bytes(),
            )
            core_dependencies = json.loads(
                (TOOLS.parent / "packaging/packages.json").read_text()
            )["arch"]["core"]
            self.assertNotIn("quickshell", core_dependencies)
            self.assertNotIn("qt6-multimedia", core_dependencies)
            self.assertNotIn("qt6-multimedia-ffmpeg", core_dependencies)
            self.assertNotIn("python-pillow", core_dependencies)
            self.assertNotIn("fish", core_dependencies)
            self.assertNotIn("fastfetch", core_dependencies)
            self.assertNotIn("dolphin", core_dependencies)
            self.assertNotIn("hypridle", core_dependencies)
            self.assertNotIn("hyprlock", core_dependencies)
            self.assertIn("kitty", core_dependencies)
            self.assertIn("qt6-base", core_dependencies)
            self.assertIn("qt6-declarative", core_dependencies)
            package_map = json.loads(
                (TOOLS.parent / "packaging/packages.json").read_text()
            )["arch"]
            self.assertTrue(
                any(item.startswith("fish: ") for item in package_map["core_optional"])
            )
            self.assertTrue(
                any(
                    item.startswith("dolphin: ")
                    for item in package_map["core_optional"]
                )
            )
            self.assertNotIn("hypridle", package_map["core"])
            self.assertIn("hypridle", package_map["session_niri"])
            self.assertIn("hypridle", package_map["session_hyprland"])
            self.assertIn(Path("usr/share/licenses/nacre/emoji-LICENSE.txt"), owned)
            self.assertIn(Path("usr/share/nacre/nacre/shell-tools/nacre-helper"), owned)
            self.assertIn(
                Path("usr/share/nacre/config/uwsm/sessions/lamella-managed.desktop"),
                owned,
            )
            self.assertNotIn(
                Path("usr/share/wayland-sessions/nacre-session-lamella.desktop"),
                owned,
            )
            self.assertIn(Path("usr/lib/nacre/nacre-helper"), owned)
            reference = base / "core/usr/share/nacre/nacre/shell-tools/nacre-helper"
            self.assertTrue(reference.is_symlink())
            self.assertEqual(
                reference.resolve(), base / "core/usr/lib/nacre/nacre-helper"
            )
            self.assertIn(
                Path("usr/share/wayland-sessions/nacre-session-niri.desktop"), owned
            )
            self.assertIn(
                "nacre session niri",
                (
                    base
                    / "session-niri/usr/share/wayland-sessions/nacre-session-niri.desktop"
                ).read_text(),
            )
            self.assertTrue(
                (
                    base / "core/usr/share/nacre/uwsm/sessions/lamella-managed.desktop"
                ).is_symlink()
            )
            fork_entry = (
                base / "core/usr/share/nacre/uwsm/sessions/lamella-managed.desktop"
            ).read_text()
            self.assertIn("Exec=lamella-session", fork_entry)
            self.assertIn("TryExec=lamella-session", fork_entry)
            self.assertEqual(
                (base / "core/usr/share/nacre/nacre/shell-tools/nacre-helper")
                .stat()
                .st_mode
                & 0o777,
                0o755,
            )
            self.assertIn(Path("usr/bin/nacre"), owned)
            core = base / "core/usr/share/nacre"
            wallpaper = (
                (core / "deployment/core/.local/state/nacre/wallpaper/last.txt")
                .read_text()
                .strip()
            )
            self.assertTrue((base / "core" / wallpaper.lstrip("/")).is_file())
            self.assertIn(
                "nacre-terminal",
                json.loads(
                    (core / "deployment/core/.config/nacre/launcher.json").read_text()
                )["favorites"],
            )
            self.assertIn(
                "command -v fish",
                (
                    core / "deployment/core/.config/nacre/terminal/kitty.conf"
                ).read_text(),
            )
            self.assertIn(Path("usr/share/nacre/brain/templates/AGENTS.md"), owned)
