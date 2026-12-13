"""The opt-in xdg-open shim falls back to the system opener without recursing."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SHIM = Path(__file__).resolve().parents[2] / "bin/xdg-open"


class XdgOpenShimTests(unittest.TestCase):
    def run_shim(self, route_ok):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            log = home / "log"
            system = home / "system-xdg-open"
            system.write_text(f'#!/bin/sh\necho system "$@" >> {log}\n')
            route = home / ".local/bin/nacre-app"
            route.parent.mkdir(parents=True)
            route.write_text(
                f'#!/bin/sh\necho route "$@" >> {log}\n{"exit 0" if route_ok else "exit 1"}\n'
            )
            shim = home / "xdg-open"
            # The shim must name /usr/bin/xdg-open absolutely; point that at a stub.
            shim.write_text(SHIM.read_text().replace("/usr/bin/xdg-open", str(system)))
            for path in (system, route, shim):
                path.chmod(0o755)
            env = {**os.environ, "HOME": str(home), "PATH": f"{home}:/usr/bin:/bin"}
            subprocess.run(
                [shim, "https://example.org/"], env=env, check=True, timeout=10
            )
            return log.read_text().splitlines()

    def test_route_handles_the_link(self):
        self.assertEqual(self.run_shim(True), ["route browser https://example.org/"])

    def test_failed_route_falls_back_to_the_system_opener_once(self):
        self.assertEqual(
            self.run_shim(False),
            ["route browser https://example.org/", "system https://example.org/"],
        )


if __name__ == "__main__":
    unittest.main()
