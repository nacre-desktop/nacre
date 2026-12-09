"""lock.sh, Nacre's one lock command, with stub lockers that only record their calls."""

from pathlib import Path
import re
import shutil
import socket
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "lock.sh"
STUBS = {
    # A real clasp lock child keeps the journal stream as its stderr.
    "clasp": 'echo "clasp-stderr" >&2; exit "${CLASP_EXIT:-0}"',
    "hyprlock": "exit 0",
    # Exit 0 only for this user's exact process names listed in RUNNING.
    "pgrep": '[ "$1 $2 $3" = "-u $(id -u) -x" ] && case " $RUNNING " in *" $4 "*) exit 0 ;; esac; exit 1',
    "systemd-cat": '[ "$1 $2" = "-t clasp" ] || exit 2; shift 2; exec "$@" 2>>"$LOG.journal"',
    # Runs the command after its options, as `--scope` does, unless the scope cannot start.
    "systemd-run": '[ "${SCOPE_EXIT:-0}" = 0 ] || exit "$SCOPE_EXIT"\n'
    'while [ "${1#--}" != "$1" ]; do shift; done; exec "$@"',
}
SCOPE = r"systemd-run --user --scope --collect --quiet --unit=nacre-lock-\d+-{} {}"


class LockCommandTests(unittest.TestCase):
    def run_lock(
        self,
        *args,
        clasp_exit=0,
        running="",
        clasp=True,
        still="still",
        manager=False,
        scope_exit=0,
    ):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        home, bin = folder / "home", folder / "bin"
        bin.mkdir()
        log = folder / "log"
        runtime = folder / "runtime"
        (runtime / "systemd").mkdir(parents=True)
        if manager:
            # The user manager's socket: lock.sh then gives each locker its own scope.
            listener = socket.socket(socket.AF_UNIX)
            self.addCleanup(listener.close)
            listener.bind(str(runtime / "systemd/private"))
        for name, body in STUBS.items():
            if name == "clasp" and not clasp:
                continue
            stub = bin / name
            stub.write_text(f'#!/bin/sh\necho "{name} $*" >> "$LOG"\n{body}\n')
            stub.chmod(0o755)
        # Only stubs and these two real tools: no real locker can ever run here.
        for tool in ("id", "timeout"):
            (bin / tool).symlink_to(shutil.which(tool))
        tools = home / ".local/share/nacre/shell/tools"
        tools.mkdir(parents=True)
        helper = tools / "nacre-helper"
        image = folder / "lock.png"
        if still == "still":
            image.write_bytes(b"png")
        helper.write_text(
            f'#!/bin/sh\n[ "$*" = lock-image ] && echo "{image if still else ""}"\n'
        )
        helper.chmod(0o755)
        palette = home / ".local/state/nacre/presentation.json"
        palette.parent.mkdir(parents=True)
        palette.write_text("{}")
        result = subprocess.run(
            ["/bin/sh", str(SCRIPT), *args],
            env={
                "HOME": str(home),
                "PATH": str(bin),
                "LOG": str(log),
                "CLASP_EXIT": str(clasp_exit),
                "RUNNING": running,
                "XDG_RUNTIME_DIR": str(runtime),
                "SCOPE_EXIT": str(scope_exit),
            },
            capture_output=True,
            text=True,
            timeout=10,
        )
        calls = log.read_text().splitlines() if log.exists() else []
        journal = Path(str(log) + ".journal")
        return (
            result,
            calls,
            journal.read_text() if journal.exists() else "",
            palette,
            image,
        )

    def test_clasp_locks_with_palette_still_and_journal(self):
        result, calls, journal, palette, image = self.run_lock("-c", "hyprlock.conf")
        self.assertEqual(result.returncode, 0, result.stderr)
        lock = f"lock --wait-ready --palette {palette} --wallpaper {image}"
        self.assertIn(f"systemd-cat -t clasp clasp {lock}", calls)
        self.assertIn(f"clasp {lock}", calls)
        self.assertFalse(any(call.startswith("hyprlock") for call in calls))
        # Clasp's stderr goes to the journal (systemd-cat -t clasp), not the caller.
        self.assertEqual(journal, "clasp-stderr\n")
        self.assertNotIn("clasp-stderr", result.stderr)

    def test_fresh_home_without_a_still_locks_without_wallpaper(self):
        for still in ("", "missing"):
            with self.subTest(still=still):
                result, calls, *_ = self.run_lock(still=still)
                self.assertEqual(result.returncode, 0, result.stderr)
                clasp = next(call for call in calls if call.startswith("clasp "))
                self.assertNotIn("--wallpaper", clasp)

    def test_failed_clasp_falls_back_to_hyprlock_only_without_a_clasp(self):
        result, calls, *_ = self.run_lock("-c", "hyprlock.conf", clasp_exit=1)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(calls[-1], "hyprlock -c hyprlock.conf")
        # A Clasp lock is up (another caller's): never stack hyprlock over it.
        result, calls, *_ = self.run_lock(clasp_exit=1, running="clasp")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(any(call.startswith("hyprlock") for call in calls))

    def test_missing_clasp_runs_hyprlock_and_a_running_hyprlock_is_kept(self):
        result, calls, *_ = self.run_lock("-c", "hyprlock.conf", clasp=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(any(call.startswith("systemd-cat") for call in calls))
        self.assertEqual(calls[-1], "hyprlock -c hyprlock.conf")
        result, calls, *_ = self.run_lock(running="hyprlock")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(
            any(call.startswith(("clasp", "hyprlock", "systemd-cat")) for call in calls)
        )

    def test_each_locker_runs_in_its_own_scope_while_the_user_manager_is_up(self):
        # A restart of the caller (hypridle, the daemon) stops only the caller's cgroup.
        result, calls, *_ = self.run_lock("-c", "hyprlock.conf", manager=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(
            any(
                re.fullmatch(
                    SCOPE.format("clasp", "systemd-cat -t clasp clasp lock .*"), c
                )
                for c in calls
            ),
            calls,
        )
        self.assertFalse(any(call.startswith("hyprlock") for call in calls))
        result, calls, *_ = self.run_lock(
            "-c", "hyprlock.conf", manager=True, clasp_exit=1
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(
            any(
                re.fullmatch(SCOPE.format("hyprlock", "hyprlock -c hyprlock.conf"), c)
                for c in calls
            ),
            calls,
        )
        self.assertEqual(calls[-1], "hyprlock -c hyprlock.conf")
        # Without the manager's socket nothing is scoped (the caller's cgroup, as before).
        result, calls, *_ = self.run_lock(clasp_exit=1)
        self.assertFalse(any(call.startswith("systemd-run") for call in calls))
        self.assertEqual(calls[-1], "hyprlock ")  # the stub logs "hyprlock $*"

    def test_a_scope_that_cannot_start_still_locks_directly(self):
        result, calls, *_ = self.run_lock(
            "-c", "hyprlock.conf", manager=True, scope_exit=1
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(any(call.startswith("clasp ") for call in calls), calls)
        self.assertEqual(calls[-1], "hyprlock -c hyprlock.conf")


if __name__ == "__main__":
    unittest.main()
