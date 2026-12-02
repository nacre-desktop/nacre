"""Repository checks must not route fixtures into the active desktop."""

import importlib.util
import os
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "repository_check", Path(__file__).parents[1] / "check.py"
)
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


class CheckEnvironmentTests(unittest.TestCase):
    def test_session_isolation_preserves_candidate_binary_and_parent_environment(self):
        inherited = {
            "NACRE_COMPOSITOR": "niri",
            "NACRE_COMPOSITOR_TOOLS": "/deployed/tools",
            "NIRI_SOCKET": "/live/socket",
            "QT_LOGGING_RULES": "*.debug=false",
            "NACRE_ORIENT_BINARY": "/candidate/orient",
        }
        with patch.dict(os.environ, inherited):
            environment = check.test_environment()
            for key in inherited:
                if key != "NACRE_ORIENT_BINARY":
                    self.assertNotIn(key, environment)
                self.assertEqual(os.environ[key], inherited[key])
            self.assertEqual(environment["NACRE_ORIENT_BINARY"], "/candidate/orient")
            self.assertEqual(environment["QT_QPA_PLATFORM"], "offscreen")
            self.assertTrue(
                environment["PYTHONPATH"].startswith(
                    str(check.ROOT / "nacre/shell-cli/src")
                )
            )

    def test_compiler_cache_survives_runtime_home_isolation(self):
        with patch.dict(os.environ, {}, clear=True):
            environment = check.test_environment()
            cache = environment["CARGO_HOME"]
            self.assertEqual(cache, str(Path.home() / ".cargo"))
            self.assertEqual(environment["CARGO_BUILD_JOBS"], "2")
            self.assertNotIn("CARGO_HOME", os.environ)
            with patch.dict(os.environ, environment, clear=True):
                os.environ["HOME"] = "/isolated-runtime-home"
                self.assertEqual(check.test_environment()["CARGO_HOME"], cache)

    def test_suites_never_see_the_account_home(self):
        account = {
            "HOME": "/home/owner",
            "XDG_CONFIG_HOME": "/home/owner/.config",
            "XDG_RUNTIME_DIR": "/run/user/1000",
            "NACRE_DAEMON_SOCKET": "/run/user/1000/nacre/daemon.sock",
        }
        with patch.dict(os.environ, account):
            environment = check.test_environment()
            again = check.test_environment()
        home = Path(environment["HOME"])
        self.assertTrue(home.name.startswith("nacre-check-home-"), home)
        self.assertTrue(home.is_dir())
        self.assertEqual(again["HOME"], str(home), "one private HOME per process")
        for key in (
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
            "XDG_DATA_HOME",
            "XDG_RUNTIME_DIR",
        ):
            self.assertTrue(Path(environment[key]).is_relative_to(home), key)
        runtime = Path(environment["XDG_RUNTIME_DIR"])
        self.assertEqual(runtime.stat().st_mode & 0o777, 0o700)
        self.assertNotIn("NACRE_DAEMON_SOCKET", environment)
