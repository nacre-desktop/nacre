"""Focused VM-driver checks; no QEMU, user session or installer is run."""

import contextlib
import importlib.util
import io
import json
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import MagicMock, patch

ARCH = Path(__file__).resolve().parents[2] / "packaging/arch"
with patch.object(sys, "path", [str(ARCH), *sys.path]):
    spec = importlib.util.spec_from_file_location("package_vm", ARCH / "test-vm.py")
    vm = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(vm)


class VMGateTests(unittest.TestCase):
    def test_panel_state_names_the_open_view(self):
        def state(is_open, launcher=False, dashboard=False, edge=""):
            return json.dumps(
                {
                    "launcher": launcher,
                    "dashboard": dashboard,
                    "edgeMenu": edge,
                    "bead": {"protocol": 1, "panelOpen": is_open},
                }
            )

        dashboard = state(True, dashboard=True)
        self.assertTrue(vm.panel_shows(dashboard, "dashboard"))
        self.assertFalse(vm.panel_shows(dashboard, "control"))
        self.assertFalse(vm.panel_shows(dashboard, None))
        self.assertTrue(vm.panel_shows(state(True, launcher=True), "launcher"))
        self.assertTrue(vm.panel_shows(state(True, edge="control"), "control"))
        # nacrectl ui prints the reply as a JSON string of the JSON text.
        self.assertTrue(vm.panel_shows(json.dumps(dashboard), "dashboard"))
        closed = state(False)
        self.assertTrue(vm.panel_shows(closed, None))
        self.assertFalse(vm.panel_shows(closed, "control"))
        for odd in (
            "",
            "null",
            "[]",
            '{"launcher":false}',
            "UI command is not in the route catalog",
        ):
            with self.assertRaisesRegex(RuntimeError, "Unexpected nacre state"):
                vm.panel_shows(odd, "control")

    def test_unrecorded_shell_state_is_a_product_leftover(self):
        paths = {
            "/home/tester/.local/state/bead/ui-health-release.json": [0, 0, 0],
            "/home/tester/.local/state/bead/ui-health-release.lock": [0, 0, 0],
            "/home/tester/.local/state/bead/ui/surface.json": [0, 0, 0],
        }
        self.assertEqual(set(vm.leftovers({}, paths)[1]), set(paths))
        self.assertEqual(vm.leftovers(paths, paths), ({}, []))

    def test_inventory_compares_restoration_and_managed_paths(self):
        path = "/home/tester/.config/gtk-3.0/settings.ini"
        original = [33188, 1000, 1000, "original-hash"]
        edited = [33188, 1000, 1000, "nacre-hash"]
        self.assertEqual(
            vm.leftovers({path: original}, {path: original}, [path]), ({}, [])
        )
        self.assertEqual(
            vm.leftovers({path: original}, {path: edited}, [path])[1], [path]
        )

    def test_product_links_units_and_runtime_files_fail(self):
        paths = {
            "/home/tester/.config/systemd/user/nacre-shell.service": [0, 0, 0],
            "/home/tester/.local/share/nacre/session.json": [0, 0, 0],
            "/home/tester/.config/quickshell/shell.qml": [
                0,
                0,
                0,
                "/usr/share/nacre/gone",
            ],
            "/home/tester/.local/bin/helper": [0, 0, 0, "/usr/lib/nacre/gone"],
            "/home/tester/.local/bin/relative": [
                0,
                0,
                0,
                "../../../../../usr/lib/nacre/gone",
            ],
            "/usr/lib/nacre/orphan": [0, 0, 0],
            "/etc/nacre/orphan": [0, 0, 0],
        }
        self.assertEqual(set(vm.leftovers({}, paths)[1]), set(paths))

    def test_repository_and_dependency_changes_are_recorded(self):
        paths = {
            "/etc/pacman.d/nacre-dev.conf": [0, 0, 0],
            "/etc/pacman.d/gnupg/pubring.gpg": [0, 0, 0],
            "/home/tester/.cache/fontconfig/cache": [0, 0, 0],
        }
        self.assertEqual(vm.leftovers({}, paths), (paths, []))

    def test_command_failure_retains_output(self):
        with patch.object(
            vm.subprocess,
            "run",
            side_effect=subprocess.CalledProcessError(
                7, ["command"], output="diagnostic"
            ),
        ):
            with self.assertRaises(subprocess.CalledProcessError) as error:
                vm.run("command")
        self.assertEqual(error.exception.stdout, "diagnostic")

    def test_stage_failure_stops_and_cleans_exact_vm(self):
        process = MagicMock()
        process.poll.return_value = None
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "proof"
            calls = []

            def fake_run(command, *args, **kwargs):
                argv = [*shlex.split(command), *map(str, args)]
                calls.append(argv)
                if argv[0] == "ssh-keygen":
                    Path(argv[-1] + ".pub").write_text("ssh-ed25519 fixture")
                if argv[0] == "ssh" and "sudo python" in argv[-1]:
                    raise subprocess.CalledProcessError(
                        9, argv, output="inventory failed"
                    )
                return ""

            argv = [
                "test-vm.py",
                "--tier",
                "niri",
                "--packages",
                tmp,
                "--base",
                tmp + "/base",
                "--out",
                str(out),
                "--lock",
                tmp + "/lock",
            ]
            with (
                patch.object(sys, "argv", argv),
                patch.object(vm, "run", fake_run),
                patch.object(vm.subprocess, "Popen", return_value=process),
                patch.object(vm.signal, "signal"),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(vm.main(), 1)
            process.terminate.assert_called_once_with()
            process.wait.assert_called_once_with(timeout=15)
            process.kill.assert_not_called()
            table = (out / "stages.txt").read_text()
            self.assertIn("FAIL", table)
            self.assertNotIn("bootstrap-install", table)
            self.assertIn("inventory failed", (out / "failure.txt").read_text())
            self.assertFalse(any("uninstall" in str(call) for call in calls))

    def test_first_login_problems_skip_the_bare_image_failures(self):
        failed = "cloud-final.service loaded failed failed Cloud-init final\n"
        self.assertEqual(vm.session_problems("ok\n", "", failed, failed, ""), [])
        problems = vm.session_problems(
            "thread 'main' panicked at src/main.rs:1\n",
            "nacre-daemon.service loaded failed failed Nacre daemon\n",
            failed + "sddm.service loaded failed failed SDDM\n",
            failed,
            "Sat 2026-11-29 14:00:00 CET 812 1000 1000 SIGSEGV present /usr/bin/nacre-shell 2.1M\n",
        )
        self.assertEqual(
            [problem.split(":")[0] for problem in problems],
            [
                "panicked at in user journal",
                "failed user unit nacre-daemon.service",
                "failed unit sddm.service",
                "core dump",
            ],
        )

    def test_sessions_start_from_the_installed_login_entry(self):
        sessions = vm.ROOT / "config/uwsm/sessions"
        for tier, entry in (
            ("niri", "nacre-niri-package"),
            ("hyprland", "nacre-hyprland-package"),
        ):
            profile = vm.login_profile(tier).replace(
                "/usr/share/wayland-sessions/$entry.desktop",
                str(sessions / (entry + ".desktop")),
            )
            # The profile's own lookup, with echo in place of exec and tty1.
            script = profile.replace('"$(tty)" = /dev/tty1', "x = x").replace(
                "exec $(", "echo $("
            )
            script = script.replace("-e /tmp/start-session", "-n x")
            ran = subprocess.run(
                ["bash", "-ec", script], capture_output=True, text=True, check=True
            )
            self.assertEqual(ran.stdout.split("\n")[0], "nacre session " + tier)
        fork = vm.login_profile("lamella")
        self.assertIn("in lamella nacre-niri-fork;", fork)
        self.assertNotIn("nacre session", fork)

    def test_package_removal_covers_clasp(self):
        pattern = vm.PACKAGES.strip("'")
        names = ["nacre", "lamella", "nacre-session-niri", "clasp", "orient"]
        self.assertTrue(all(re.search(pattern, name) for name in names))
        self.assertFalse(re.search(pattern, "claspx") or re.search(pattern, "nacres"))

    def test_upgrade_source_is_a_url_or_a_directory(self):
        self.assertEqual(
            vm.upgrade_source("https://nacre-desktop.github.io/nacre/"),
            "https://nacre-desktop.github.io/nacre",
        )
        self.assertEqual(vm.upgrade_source("/tmp/old"), Path("/tmp/old"))

    def test_upgrade_from_needs_packages(self):
        argv = ["test-vm.py", "--tier", "niri", "--repo", "http://x", "--base", "b"]
        argv += ["--out", "o", "--lock", "l", "--upgrade-from", "https://x"]
        with (
            patch.object(sys, "argv", argv),
            contextlib.redirect_stderr(io.StringIO()),
            self.assertRaises(SystemExit),
        ):
            vm.main()

    def test_renderer_embeds_frontend_and_keeps_production_trust(self):
        bootstrap = vm.render_bootstrap(vm.ROOT)
        self.assertNotIn("@NACRE_PACMAN_FRONTEND@", bootstrap)
        self.assertIn("--proto '=https'", bootstrap)
        self.assertIn("fingerprint=886CBE272BA30B44DBB55F66714CFAAC876C349E", bootstrap)


if __name__ == "__main__":
    unittest.main()
