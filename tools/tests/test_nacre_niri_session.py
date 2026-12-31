"""Nacre's fork session uses the existing generated configuration safely."""

import importlib.util
import json
import os
import re
from pathlib import Path
import shlex
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location(
    "package_niri_session", ROOT / "tools/package_niri.py"
)
package_niri = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package_niri)
hyprland_spec = importlib.util.spec_from_file_location(
    "package_hyprland_session", ROOT / "tools/package_hyprland.py"
)
package_hyprland = importlib.util.module_from_spec(hyprland_spec)
hyprland_spec.loader.exec_module(package_hyprland)
session_spec = importlib.util.spec_from_file_location(
    "package_sessions_under_test", ROOT / "tools/package_sessions.py"
)
package_sessions = importlib.util.module_from_spec(session_spec)
session_spec.loader.exec_module(package_sessions)


class NacreNiriSessionTests(unittest.TestCase):
    def test_packagers_preserve_generated_power_policies_and_seed_safe_files(self):
        profile = {
            "workspaceCount": 1,
            "workspaceNames": ["one"],
            "routes": [],
            "brainWorkspace": None,
            "windowTrashBindings": False,
        }
        keyboard = {"layout": "us", "model": "", "variant": "", "options": ""}
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            home = base / "home"
            home.mkdir()

            def niri_files(output):
                return package_niri.files(
                    ROOT, home, profile, keyboard, output, {}, validate_config=False
                )

            niri_policy_path = Path(".config/nacre/niri/power-policy.kdl")
            generated = niri_files(base / "generated")
            safe_policy = generated[niri_policy_path].read_text()
            self.assertIn('lid-close { spawn "true"; }', safe_policy)
            self.assertIn('spawn "loginctl" "lock-session"', safe_policy)
            self.assertNotIn('spawn "systemctl" "suspend"', safe_policy)
            idle_path = Path(".config/nacre/power-idle.conf")
            self.assertEqual(generated[idle_path].read_text(), "")
            # Without unlock acceptance packaged niri locks (also before suspend) but never idles.
            idle_config = generated[
                Path(".config/nacre/niri/hypridle.conf")
            ].read_text()
            self.assertIn("before_sleep_cmd = loginctl lock-session", idle_config)
            self.assertNotIn("source =", idle_config)
            # Clasp via lock.sh; hyprlock keeps its config as the fallback.
            self.assertIn(
                "lock_cmd = "
                + str(home / ".local/share/nacre/shell/tools/lock.sh")
                + " -c "
                + str(home / ".config/hypr/hyprlock.conf")
                + "\n",
                idle_config,
            )
            self.assertIn("inhibit_sleep = 3\n", idle_config)

            configured_policy = (
                '// Generated policy\nswitch-events { lid-close { spawn "true"; }; }\n'
            )
            configured_idle = "listener { timeout = 600 on-timeout = true }\n"
            (home / niri_policy_path).parent.mkdir(parents=True, exist_ok=True)
            (home / niri_policy_path).write_text(configured_policy)
            (home / idle_path).write_text(configured_idle)
            preserved = niri_files(base / "preserved")
            self.assertEqual(preserved[niri_policy_path].read_text(), configured_policy)
            self.assertEqual(preserved[idle_path].read_text(), configured_idle)

            hypr_home = base / "hypr-home"
            hypr_home.mkdir()
            hypr_idle_path = Path(".config/nacre/power-idle.conf")
            hypr_config = Path(".config/hypr/hypridle.conf")
            common = {hypr_config: ROOT / "config/hypr/hypridle.conf"}

            def hypr_files(output):
                return package_hyprland.files(
                    ROOT, hypr_home, profile, keyboard, output, common
                )

            fresh_hypr = hypr_files(base / "hypr-fresh")
            self.assertEqual(fresh_hypr[hypr_idle_path].read_text(), "")
            hypr_idle = fresh_hypr[hypr_config].read_text()
            self.assertIn("source = ~/.config/nacre/power-idle.conf", hypr_idle)
            self.assertIn(
                "lock_cmd = ~/.local/share/nacre/shell/tools/lock.sh\n", hypr_idle
            )
            self.assertIn("inhibit_sleep = 3\n", hypr_idle)
            configured_hypr_idle = "listener { timeout = 900 on-timeout = true }\n"
            (hypr_home / hypr_idle_path).parent.mkdir(parents=True, exist_ok=True)
            (hypr_home / hypr_idle_path).write_text(configured_hypr_idle)
            preserved_hypr = hypr_files(base / "hypr-preserved")
            self.assertEqual(
                preserved_hypr[hypr_idle_path].read_text(), configured_hypr_idle
            )

    def test_lock_service_adds_idle_listeners_only_when_the_gate_allows(self):
        profile = {
            "workspaceCount": 1,
            "workspaceNames": ["one"],
            "routes": [],
            "brainWorkspace": None,
            "windowTrashBindings": False,
        }
        keyboard = {"layout": "us", "model": "", "variant": "", "options": ""}
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            home = base / "home"
            home.mkdir()
            generated = package_niri.files(
                ROOT, home, profile, keyboard, base / "out", {}, validate_config=False
            )
            unit = generated[
                Path(".config/systemd/user/nacre-niri-lock.service")
            ].read_text()
            start = next(
                line for line in unit.splitlines() if line.startswith("ExecStart=")
            )
            receipt = base / "receipt"
            hypridle = base / "hypridle"
            hypridle.write_text('#!/bin/sh\nprintf %s "$2" > "$RECEIPT"\n')
            hypridle.chmod(0o755)
            argv = shlex.split(
                start.removeprefix("ExecStart=")
                .replace("%h", str(home))
                .replace("/usr/bin/hypridle", str(hypridle))
            )
            helper = home / ".local/share/nacre/shell/tools/nacre-helper"

            def selected(gate):
                if gate is not None:
                    helper.parent.mkdir(parents=True, exist_ok=True)
                    # Exit 0 only for the daemon's exact gate query in niri context.
                    helper.write_text(
                        '#!/bin/sh\n[ "$XDG_CURRENT_DESKTOP $*" = '
                        '"niri niri-session-gate idle" ] || exit 2\nexit ' + gate + "\n"
                    )
                    helper.chmod(0o755)
                subprocess.run(
                    argv,
                    env={
                        **os.environ,
                        "RECEIPT": str(receipt),
                        "XDG_CURRENT_DESKTOP": "Hyprland",
                    },
                    check=True,
                    timeout=10,
                )
                return generated[
                    Path(receipt.read_text()).relative_to(home)
                ].read_text()

            for gate in (None, "1"):
                denied = selected(gate)
                self.assertIn("/shell/tools/lock.sh -c ", denied)
                self.assertIn("before_sleep_cmd = loginctl lock-session", denied)
                self.assertNotIn("source =", denied)
            allowed = selected("0")
            self.assertIn("/shell/tools/lock.sh -c ", allowed)
            self.assertIn("before_sleep_cmd = loginctl lock-session", allowed)
            self.assertIn("source = ~/.config/nacre/power-idle.conf", allowed)

    def test_prepared_wrapper_keeps_fork_selected_for_offline_queries(self):
        wrapper = (ROOT / "config/uwsm/niri-session-bin/niri").read_text()
        self.assertIn('if [ "${NACRE_NIRI_FORK:-0}" = 1 ]', wrapper)
        self.assertIn("fork=/usr/bin/nacre-niri", wrapper)
        self.assertIn('exec "$fork" "$@"', wrapper)
        self.assertIn(
            "fork was selected but its version identity did not match", wrapper
        )

    def test_nacre_niri_command_uses_fork_binary_and_shared_config(self):
        config = Path(
            "/home/test/.local/share/nacre/niri-on-pc/session/config/config.kdl"
        )
        command = package_niri.command(config, "nacre-niri")
        self.assertEqual(command[command.index("-D") + 1], "niri")
        self.assertEqual(command[command.index("--") + 1], "/usr/bin/nacre-niri")
        self.assertEqual(command[-3:], ["--session", "--config", str(config)])
        stock = package_niri.command(config)
        self.assertEqual(stock[stock.index("--") + 1], "niri")

    def test_fork_validator_uses_packaged_binary(self):
        with patch.object(package_niri.subprocess, "run") as run:
            package_niri.validate(Path("/fixture/config.kdl"), "nacre-niri")
        self.assertEqual(
            run.call_args.args[0],
            ["/usr/bin/nacre-niri", "validate", "-c", "/fixture/config.kdl"],
        )

    def test_stock_and_fork_validate_separate_private_home_configs(self):
        fork = os.environ.get("NACRE_NIRI_BINARY")
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory) / "home"
            home.mkdir()
            settings = home / ".config/nacre/desktop.json"
            settings.parent.mkdir(parents=True)
            settings.write_text(json.dumps({"lipHoverDelay": 800}))
            output = Path(directory) / "generated"
            generated = package_niri.files(
                ROOT,
                home,
                {
                    "workspaceCount": 1,
                    "workspaceNames": ["one"],
                    "routes": [],
                    "brainWorkspace": None,
                    "windowTrashBindings": False,
                },
                {"layout": "us", "model": "", "variant": "", "options": ""},
                output,
                {},
                validate_config=False,
            )
            config = generated[Path(".config/nacre/niri/config.kdl")]
            overlay = generated[Path(".config/nacre/niri/nacre-niri.kdl")]
            native_unsupported_path = Path(
                ".config/nacre/niri/nacre-niri-unsupported.json"
            )
            native_unsupported = json.loads(
                generated[native_unsupported_path].read_text()
            )["unsupported"]
            stock_unsupported = json.loads(
                generated[Path(".config/nacre/niri/unsupported.json")].read_text()
            )["unsupported"]
            bindings = generated[Path(".config/nacre/niri/bindings.kdl")]
            for action in (
                "focus-collection-next",
                "focus-collection-previous",
                "toggle-collections-view",
                "create-collection",
                "move-window-to-collection-next",
                "move-window-to-collection-previous",
            ):
                self.assertNotIn(action, config.read_text())
                self.assertNotIn(action, bindings.read_text())
                self.assertIn(action, overlay.read_text())
            overlay_text = overlay.read_text()
            generated_stock = config.read_text() + bindings.read_text()
            for key, action in (
                ("Super+h", "move-window-to-scratchpad"),
                ("Super+Shift+H", "restore-last-hidden-window"),
                ("Super+p", "toggle-window-pinned"),
                ("Super+Ctrl+Shift+Q", "force-close-window"),
                (
                    "Super+Alt+H",
                    "restore-current-workspace-hidden-windows",
                ),
            ):
                self.assertIn(key, overlay_text)
                self.assertIn(action, overlay_text)
                self.assertNotIn(action, generated_stock)
            self.assertNotIn("Super+Alt+h", overlay_text)
            self.assertIn('hotkey-overlay-title="Nacre:restore"', overlay_text)
            self.assertIn('hotkey-overlay-title="Nacre:force-close"', overlay_text)
            self.assertIn('hotkey-overlay-title="Nacre:restore-current"', overlay_text)
            self.assertEqual(overlay_text.count("open-pinned true"), 3)
            self.assertNotIn("open-pinned true", generated_stock)
            expected_capabilities = {
                "SUPER + H": "scratchpad",
                "SUPER + SHIFT + H": "window_restore",
                "SUPER + ALT + H": "window_restore",
                "SUPER + P": "window_pinning",
                "SUPER + CTRL + SHIFT + Q": "force_close",
            }
            stock_keys = {row.get("id") for row in stock_unsupported}
            self.assertLessEqual(
                {
                    "SUPER + H",
                    "SUPER + SHIFT + H",
                    "SUPER + ALT + H",
                    "SUPER + P",
                },
                stock_keys,
            )
            for supported_key, capability in expected_capabilities.items():
                if not any(row.get("id") == supported_key for row in stock_unsupported):
                    continue
                native_row = next(
                    row for row in native_unsupported if row.get("id") == supported_key
                )
                stock_row = next(
                    row for row in stock_unsupported if row.get("id") == supported_key
                )
                self.assertIs(native_row.get("stockNiriUnsupported"), True)
                self.assertEqual(native_row.get("nacreNiriCapability"), capability)
                self.assertEqual(
                    {
                        key: value
                        for key, value in native_row.items()
                        if key
                        not in {
                            "stockNiriUnsupported",
                            "nacreNiriCapability",
                            "nacreNiriLimitation",
                        }
                    },
                    stock_row,
                )
                if capability == "force_close":
                    self.assertEqual(
                        native_row.get("nacreNiriLimitation"),
                        "Disconnects the owning Wayland client and its sibling windows; X11 clients are unsupported",
                    )
            for rule_id in (
                "nacre-audio-mixer",
                "nacre-share-picker",
                "nacre-picture-in-picture",
            ):
                self.assertTrue(
                    any(row.get("id") == rule_id for row in stock_unsupported)
                )
                native_row = next(
                    row for row in native_unsupported if row.get("id") == rule_id
                )
                stock_row = next(
                    row for row in stock_unsupported if row.get("id") == rule_id
                )
                self.assertIs(native_row.get("stockNiriUnsupported"), True)
                self.assertEqual(
                    native_row.get("nacreNiriCapability"), "window_pinning"
                )
                self.assertEqual(
                    {
                        key: value
                        for key, value in native_row.items()
                        if key
                        not in {
                            "stockNiriUnsupported",
                            "nacreNiriCapability",
                            "nacreNiriLimitation",
                        }
                    },
                    stock_row,
                )
            self.assertNotIn("edge-triggers", config.read_text())
            self.assertNotIn("nacre { edge-triggers; }", overlay.read_text())
            self.assertIn("cue;", overlay.read_text())
            self.assertIn(
                "left { action { event; }; dwell-time-ms 800; trigger-distance 10; trigger-length 144; }",
                overlay.read_text(),
            )
            self.assertIn(
                "right { action { event; }; dwell-time-ms 800; trigger-distance 10; trigger-length 144; }",
                overlay.read_text(),
            )
            self.assertIn(
                "top { action { event; }; dwell-time-ms 800; trigger-distance 50; trigger-length 208; }",
                overlay.read_text(),
            )
            self.assertIn(
                "bottom { action { event; }; dwell-time-ms 800; trigger-distance 10; }",
                overlay.read_text(),
            )
            env = {**os.environ, "HOME": str(home)}
            subprocess.run(
                ["/usr/bin/niri", "validate", "-c", str(config)],
                check=True,
                env=env,
            )
            if fork:
                subprocess.run(
                    [fork, "validate", "-c", str(overlay)],
                    check=True,
                    env=env,
                )

    def test_offline_unsupported_report_annotates_all_native_capabilities(self):
        rows = [
            {
                "source": "hypr/conf/keybinding.lua",
                "kind": "binding",
                "id": key,
                "reason": "stock reason",
            }
            for key in (
                "SUPER + H",
                "SUPER + SHIFT + H",
                "SUPER + ALT + H",
                "SUPER + P",
                "SUPER + CTRL + SHIFT + Q",
            )
        ]
        rows.extend(
            {
                "source": "hypr/conf/nacre.lua",
                "kind": "window-rule",
                "id": rule_id,
                "reason": "stock rule reason",
            }
            for rule_id in (
                "nacre-audio-mixer",
                "nacre-share-picker",
                "nacre-picture-in-picture",
            )
        )
        result = json.loads(
            package_niri.nacre_niri_unsupported(
                json.dumps({"backend": "niri", "unsupported": rows})
            )
        )
        self.assertEqual(len(result["unsupported"]), len(rows))
        annotations = {row["id"]: row for row in result["unsupported"]}
        for key, capability in {
            "SUPER + H": "scratchpad",
            "SUPER + SHIFT + H": "window_restore",
            "SUPER + ALT + H": "window_restore",
            "SUPER + P": "window_pinning",
            "SUPER + CTRL + SHIFT + Q": "force_close",
        }.items():
            row = annotations[key]
            self.assertIs(row["stockNiriUnsupported"], True)
            self.assertEqual(row["nacreNiriCapability"], capability)
            self.assertEqual(row["reason"], "stock reason")
        self.assertEqual(
            annotations["SUPER + CTRL + SHIFT + Q"]["nacreNiriLimitation"],
            "Disconnects the owning Wayland client and its sibling windows; "
            "X11 clients are unsupported",
        )
        for rule_id in (
            "nacre-audio-mixer",
            "nacre-share-picker",
            "nacre-picture-in-picture",
        ):
            row = annotations[rule_id]
            self.assertIs(row["stockNiriUnsupported"], True)
            self.assertEqual(row["nacreNiriCapability"], "window_pinning")
            self.assertEqual(row["reason"], "stock rule reason")

    def test_edge_trigger_delay_defaults_and_rejects_invalid_saved_values(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            self.assertEqual(package_niri.edge_trigger_delay(home), 350)
            settings = home / ".config/nacre/desktop.json"
            settings.parent.mkdir(parents=True)
            settings.write_text(json.dumps({"lipHoverDelay": 0}))
            self.assertEqual(package_niri.edge_trigger_delay(home), 0)
            settings.write_text(json.dumps({"lipHoverDelay": 801}))
        self.assertEqual(package_niri.edge_trigger_delay(home), 350)
        self.assertIn("dwell-time-ms 800", package_niri.edge_trigger_config(800))

    def test_nacre_niri_generated_edge_cues_match_configured_handle_depths(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            settings = home / ".config/nacre/desktop.json"
            settings.parent.mkdir(parents=True)
            settings.write_text(
                json.dumps(
                    {
                        "frameWidth": 14,
                        "topBarEnabled": True,
                        "frameTopEnabled": False,
                    }
                )
            )
            self.assertEqual(
                package_niri.edge_trigger_distances(home), (14, 14, 40, 14)
            )
            config = package_niri.edge_trigger_config(
                350, package_niri.edge_trigger_distances(home)
            )
            self.assertIn("cue;", config)
            self.assertIn(
                "left { action { event; }; dwell-time-ms 350; trigger-distance 14; trigger-length 144; }",
                config,
            )
            self.assertIn(
                "right { action { event; }; dwell-time-ms 350; trigger-distance 14; trigger-length 144; }",
                config,
            )
            self.assertIn(
                "top { action { event; }; dwell-time-ms 350; trigger-distance 40; trigger-length 208; }",
                config,
            )
            self.assertIn(
                "bottom { action { event; }; dwell-time-ms 350; trigger-distance 14; }",
                config,
            )

    def test_nacre_session_dispatch_selects_fork_launcher(self):
        backend = SimpleNamespace(supported=lambda root: True, session=Mock())
        with (
            patch.object(package_sessions, "registry", return_value={"nacre-niri": {}}),
            patch.object(package_sessions, "integration", return_value=backend),
        ):
            package_sessions.start(Path("/fixture/nacre"), "nacre-niri")
        backend.session.assert_called_once_with(compositor="nacre-niri")

    def test_stock_session_clears_fork_selector_and_keeps_standard_niri_path(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            config = home / ".config/nacre/niri/config.kdl"
            config.parent.mkdir(parents=True)
            config.write_text("// stock session fixture\n")
            standard_bindings = home / ".config/nacre/niri/bindings.kdl"
            managed_dir = home / ".local/share/nacre/niri-on-pc/session/config"
            managed_dir.mkdir(parents=True)
            managed_bindings = managed_dir / "bindings.kdl"
            generated = (
                "// generated stock bindings\nbinds { Super+Q { close-window; } }\n"
            )
            standard_bindings.write_text(generated)
            managed_bindings.write_text(generated)
            custom = home / ".config/nacre/niri/custom.kdl"
            custom.write_text("binds { Super+F12 { close-window; } }\n")
            with (
                patch.object(package_niri, "validate"),
                patch.object(package_niri.subprocess, "run"),
                patch.object(package_niri.os, "execvpe") as execute,
                patch.dict(
                    package_niri.os.environ, {"NACRE_NIRI_FORK": "stale"}, clear=True
                ),
            ):
                package_niri.session(home)
            environment = execute.call_args.args[2]
            self.assertEqual(environment["NACRE_NIRI_FORK"], "0")
            self.assertEqual(execute.call_args.args[1][6], "niri")
            self.assertEqual(environment["XDG_CURRENT_DESKTOP"], "niri")
            self.assertIn("NACRE_NIRI_FORK", environment["UWSM_FINALIZE_VARNAMES"])
            self.assertEqual(standard_bindings.read_text(), generated)
            self.assertEqual(managed_bindings.read_text(), generated)
            self.assertEqual(
                custom.read_text(), "binds { Super+F12 { close-window; } }\n"
            )

    def test_fork_session_prefers_prepared_overlay_and_falls_back_to_shared_config(
        self,
    ):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            prepared = home / ".local/share/nacre/niri-on-pc/session"
            config = prepared / "config/config.kdl"
            config.parent.mkdir(parents=True)
            config.write_text("// shared generated configuration\n")
            (prepared / "source-revision").write_text("a" * 40)
            overlay = config.with_name("nacre-niri.kdl")
            overlay.write_text(
                'include "config.kdl"\nbinds { Super+Ctrl+Tab { focus-collection-next; } }\n'
            )
            with (
                patch.object(package_niri, "validate") as validate,
                patch.object(package_niri.subprocess, "run") as run,
                patch.object(package_niri.os, "execvpe") as execute,
                patch.dict(
                    package_niri.os.environ, {"NACRE_NIRI_FORK": "stale"}, clear=True
                ),
            ):
                package_niri.session(home, compositor="nacre-niri")
            validate.assert_called_once_with(overlay, "nacre-niri")
            args, environment = execute.call_args.args[1:]
            self.assertEqual(args[args.index("--") + 1], "/usr/bin/nacre-niri")
            self.assertEqual(args[-3:], ["--session", "--config", str(overlay)])
            self.assertEqual(environment["NACRE_COMPOSITOR"], "niri")
            self.assertEqual(environment["XDG_CURRENT_DESKTOP"], "niri")
            self.assertEqual(environment["NACRE_NIRI_FORK"], "1")
            self.assertEqual(environment["NIRI_CONFIG"], str(overlay))
            self.assertIn("NIRI_SOCKET", environment["UWSM_WAIT_VARNAMES"])
            self.assertIn("XCURSOR_THEME", environment["UWSM_FINALIZE_VARNAMES"])
            self.assertIn("NACRE_NIRI_FORK", environment["UWSM_FINALIZE_VARNAMES"])
            run.assert_called_once_with(
                ["systemctl", "--user", "daemon-reload"], check=True
            )

    def test_fork_session_falls_back_to_shared_config_without_overlay(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            config = home / ".config/nacre/niri/config.kdl"
            config.parent.mkdir(parents=True)
            config.write_text("// package setup fixture\n")
            with (
                patch.object(package_niri, "validate") as validate,
                patch.object(package_niri.subprocess, "run"),
                patch.object(package_niri.os, "execvpe") as execute,
                patch.dict(package_niri.os.environ, {}, clear=True),
            ):
                package_niri.session(home, compositor="nacre-niri")
            validate.assert_called_once_with(config, "nacre-niri")
            self.assertEqual(execute.call_args.args[2]["NIRI_CONFIG"], str(config))

    def test_fork_session_prefers_overlay_beside_nacre_generated_config(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            config = home / ".config/nacre/niri/config.kdl"
            config.parent.mkdir(parents=True)
            config.write_text("// stock config\n")
            overlay = config.with_name("nacre-niri.kdl")
            overlay.write_text('include "config.kdl"\n')
            with (
                patch.object(package_niri, "validate") as validate,
                patch.object(package_niri.subprocess, "run"),
                patch.object(package_niri.os, "execvpe") as execute,
                patch.dict(package_niri.os.environ, {}, clear=True),
            ):
                package_niri.session(home, compositor="nacre-niri")
            validate.assert_called_once_with(overlay, "nacre-niri")
            self.assertEqual(execute.call_args.args[2]["NIRI_CONFIG"], str(overlay))

    def test_invalid_custom_kdl_starts_without_it_and_tells_the_user(self):
        def reaches_custom(path):
            names = re.findall(r'(?m)^include "([^"]+)"$', path.read_text())
            return any(
                Path(name).name == "custom.kdl" or reaches_custom(path.parent / name)
                for name in names
            )

        def fake_niri(always_fail):
            def run(command, **options):
                if command[1:2] == ["validate"] and (
                    always_fail or reaches_custom(Path(command[-1]))
                ):
                    raise subprocess.CalledProcessError(
                        1, command, stderr="custom.kdl:1: unknown node `typo`\n"
                    )

            return run

        for compositor, started in (
            ("niri", "config-without-custom.kdl"),
            ("nacre-niri", "nacre-niri-without-custom.kdl"),
        ):
            with self.subTest(compositor), tempfile.TemporaryDirectory() as folder:
                niri = Path(folder) / ".config/nacre/niri"
                niri.mkdir(parents=True)
                generated = {
                    "config.kdl": '// generated\ninclude "custom.kdl"\n',
                    "nacre-niri.kdl": 'include "config.kdl"\nbinds {}\n',
                    "custom.kdl": "typo\n",
                }
                for name, text in generated.items():
                    (niri / name).write_text(text)
                with (
                    patch.object(package_niri.subprocess, "run", fake_niri(False)),
                    patch.object(package_niri.subprocess, "Popen") as notice,
                    patch.object(package_niri.os, "execvpe") as execute,
                    patch.dict(package_niri.os.environ, {}, clear=True),
                ):
                    package_niri.session(Path(folder), compositor=compositor)
                    self.assertEqual(execute.call_args.args[1][-1], str(niri / started))
                    self.assertFalse(reaches_custom(niri / started))
                    message = " ".join(notice.call_args.args[0])
                    self.assertIn("custom.kdl", message)
                    self.assertIn("unknown node `typo`", message)
                    for name, text in generated.items():
                        self.assertEqual((niri / name).read_text(), text)
                    # Still invalid without custom.kdl: today's error, no session.
                    execute.reset_mock()
                    with (
                        patch.object(package_niri.subprocess, "run", fake_niri(True)),
                        self.assertRaisesRegex(RuntimeError, "unknown node"),
                    ):
                        package_niri.session(Path(folder), compositor=compositor)
                    execute.assert_not_called()

    def test_uwsm_env_exports_shared_config_and_keeps_stock_override_separate(self):
        script = ROOT / "config/uwsm/env-niri"
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            prepared = home / ".local/share/nacre/niri-on-pc/session"
            (prepared / "config").mkdir(parents=True)
            (prepared / "source-revision").write_text("fixture\n")
            wrapper_dir = home / ".config/uwsm/session-bin"
            wrapper_dir.mkdir(parents=True)
            loginctl = wrapper_dir / "loginctl"
            loginctl.write_text("#!/bin/sh\nexit 0\n")
            loginctl.chmod(0o755)

            def source(fork):
                environment = {
                    **os.environ,
                    "HOME": str(home),
                    "PATH": "/fixture/bin",
                    "NACRE_NIRI_FORK": "1" if fork else "",
                }
                output = subprocess.check_output(
                    [
                        "/bin/sh",
                        "-c",
                        '. "$1"; printf "NIRI_CONFIG=%s\\nPATH=%s\\nNACRE_COMPOSITOR=%s\\nLOGINCTL=%s\\n" "$NIRI_CONFIG" "$PATH" "$NACRE_COMPOSITOR" "$(command -v loginctl)"',
                        "probe",
                        str(script),
                    ],
                    env=environment,
                    text=True,
                )
                return dict(
                    line.split("=", 1) for line in output.splitlines() if "=" in line
                )

            stock = source(False)
            fork = source(True)
            shared = str(prepared / "config/config.kdl")
            wrapped = str(wrapper_dir)
            self.assertEqual(stock["NIRI_CONFIG"], shared)
            self.assertTrue(stock["PATH"].startswith(wrapped))
            self.assertEqual(stock["LOGINCTL"], str(loginctl))
            self.assertEqual(fork["NIRI_CONFIG"], shared)
            self.assertTrue(fork["PATH"].startswith(wrapped))
            self.assertEqual(fork["LOGINCTL"], str(loginctl))
            command = package_niri.command(Path(shared), "nacre-niri")
            self.assertEqual(command[command.index("--") + 1], "/usr/bin/nacre-niri")


if __name__ == "__main__":
    unittest.main()
