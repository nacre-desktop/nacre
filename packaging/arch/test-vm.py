#!/usr/bin/env python3
"""Fresh Arch tty1 gate; run under a resource slot with QEMU/KVM and virgl.

Archives become a guest-only signed repository; --repo accepts a published root.
--upgrade-from installs an older archive set first, then upgrades to --packages;
given a published repo URL, it installs that repo with its own installer, upgrades
with plain pacman -Syu, and runs `nacre update` only once the session has started.
"""

import argparse
import fcntl
import json
from pathlib import Path
import posixpath
import re
import shlex
import signal
import socket
import subprocess
import time
from urllib.request import urlopen

from repository import ROOT, render_bootstrap

PUBLIC = "https://nacre-desktop.github.io/nacre"
FINGERPRINT = "886CBE272BA30B44DBB55F66714CFAAC876C349E"

QEMU = """nice -n 10 qemu-system-x86_64 -machine q35,accel=kvm
    -cpu host -smp 4 -m 6144 -device virtio-net-pci,netdev=net0
    -device virtio-rng-pci -device virtio-vga-gl
    -display egl-headless,rendernode=/dev/dri/renderD128 -rtc base=utc -monitor none"""

MARKER = "kitty --config NONE -o background=#ff00ff -o foreground=#ff00ff"
ENVIRONMENT = 'export XDG_RUNTIME_DIR=/run/user/$(id -u); eval "$(systemctl --user show-environment | sed "s/^/export /" )"; '

# The login entries a display manager lists, newest name first (r406 named niri's nacre-niri).
ENTRIES = {
    "lamella": "lamella nacre-niri-fork",  # its name until January 2027
    "niri": "nacre-session-niri nacre-niri",
    "hyprland": "nacre-hyprland",
}
# An upgrade run starts on packages from before the rename, which only know nacre-niri.
MSG = {"lamella": "$(command -v lamella || echo nacre-niri)"}
# Nacre's own packages; setup installs clasp by name, so -Rns of the rest keeps it.
PACKAGES = "'^((nacre|lamella)($|-)|clasp$|orient$)'"

# A file setup seeds once and then leaves to the user (0101: kept when edited).
USER_EDIT = {
    "lamella": ".config/nacre/niri/custom.kdl",
    "niri": ".config/nacre/niri/custom.kdl",
    "hyprland": ".config/nacre/hypridle.local.conf",
}

# The visible launcher entries among Nacre's panel apps, by path, then the profile's components.
APP_ENTRIES = r"""
IFS=: dirs=${XDG_DATA_HOME:-$HOME/.local/share}:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}
for d in $dirs; do
  for n in dashboard control-centre ai-chat; do
    f=$d/applications/nacre-$n.desktop
    [ -e "$f" ] && ! grep -qE '^(NoDisplay|Hidden)=true' "$f" && echo "$f"
  done
done
echo components=$(jq -c .components ~/.config/nacre/profile.json 2>/dev/null || :)
"""

# The smallest mean difference (0-255) between the screen and the default wallpaper's blurred login
# picture, on a coarse grid that skips the bar, over 45 s.
RESEMBLANCE = r"""
import struct, subprocess, time, zlib
from pathlib import Path
data, at, chunks = Path("/usr/share/nacre/deployment/core/.local/state/nacre/shell/login-preview/background.png").read_bytes(), 8, []
while at < len(data):
    size = struct.unpack(">I", data[at:at + 4])[0]
    if data[at + 4:at + 8] == b"IDAT":
        chunks.append(data[at + 8:at + 8 + size])
    at += size + 12
(w, h), kind = struct.unpack(">II", data[16:24]), data[25]
assert kind == 2 and data[24] == 8, "The login picture is not an 8-bit RGB PNG"
raw, rows, above, span = zlib.decompress(b"".join(chunks)), [], bytes(w * 3), w * 3 + 1
for y in range(h * 9 // 10):  # undo the PNG row filters
    line, how = bytearray(raw[y * span + 1:(y + 1) * span]), raw[y * span]
    for i in range(len(line)):
        a, b, c = (line[i - 3] if i >= 3 else 0), above[i], (above[i - 3] if i >= 3 else 0)
        if how == 4:
            pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
            how_value = a if pa <= pb and pa <= pc else b if pb <= pc else c
        else:
            how_value = (0, a, b, (a + b) // 2)[how]
        line[i] = line[i] + how_value & 255
    rows.append(line)
    above = line
best = 255.0
for attempt in range(15):
    shot = subprocess.run(["grim", "-t", "ppm", "-"], capture_output=True, check=True).stdout.split(b"\n", 3)
    (W, H), pixels = map(int, shot[1].split()), shot[3]
    scale, total, count = max(W / w, H / h), 0, 0
    for fy in range(25, 81, 11):
        for fx in range(10, 91, 10):
            x, y = W * fx // 100, H * fy // 100
            px = min(w - 1, max(0, int((x - W / 2) / scale + w / 2)))
            py = min(len(rows) - 1, max(0, int((y - H / 2) / scale + h / 2)))
            for c in range(3):
                box = [pixels[((y + dy) * W + x + dx) * 3 + c] for dy in range(-5, 6) for dx in range(-5, 6)]
                total += abs(sum(box) / len(box) - rows[py][px * 3 + c]) / 3
            count += 1
    best = min(best, total / count)
    if best < 20:
        break
    time.sleep(3)
print(round(best, 1))
"""

# Runs `nacre update` on a pty like a user in a session terminal taking every default.
UPDATE = r"""
import os, pty, re, select
answers = [
    (rb"\(yes/no\) \[no\]: (?:\x1b\[[0-9;?]*[a-zA-Z])*$", b"yes\n"),
    (rb"\[[yY]/[nN]\] (?:\x1b\[[0-9;?]*[a-zA-Z])*$", b"y\n"),
    (rb"Press Enter to close\.(?:\x1b\[[0-9;?]*[a-zA-Z])*$", b"\n"),
    (rb"\]: (?:\x1b\[[0-9;?]*[a-zA-Z])*$", b"\n"),
]
pid, fd = pty.fork()
if pid == 0:
    os.execvp("nacre", ["nacre", "update"])
tail = b""
while select.select([fd], [], [], 600)[0]:
    try:
        data = os.read(fd, 4096)
    except OSError:
        break
    if not data:
        break
    os.write(1, data)
    tail = (tail + data)[-300:]
    for pattern, reply in answers:
        if re.search(pattern, tail):
            os.write(fd, reply)
            tail = b""
            break
else:
    raise SystemExit("nacre update stalled")
raise SystemExit(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]))
"""

INVENTORY = r"""
import hashlib, json, os, stat
from pathlib import Path
result = {}
for root in ('/etc', '/home/tester', '/usr/share/nacre', '/usr/lib/nacre'):
    for folder, dirs, files in os.walk(root):
        for name in dirs + files:
            p = Path(folder) / name
            s = p.lstat()
            value = [s.st_mode, s.st_uid, s.st_gid]
            if p.is_symlink():
                value.append(os.readlink(p))
            elif stat.S_ISREG(s.st_mode):
                value.append(hashlib.sha256(p.read_bytes()).hexdigest())
            result[str(p)] = value
print(json.dumps(result, sort_keys=True))
"""


def run(command, *args, **kwargs):
    return subprocess.check_output(
        [*shlex.split(command), *map(str, args)],
        text=True,
        stderr=subprocess.STDOUT,
        **kwargs,
    )


def login_profile(tier):
    """tty1's ~/.bash_profile: run the installed entry's Exec line, as a display manager does."""
    return (
        'if [ -e /tmp/start-session ] && [ "$(tty)" = /dev/tty1 ]; then\n'
        f"  for entry in {ENTRIES[tier]}; do\n"
        "    entry=/usr/share/wayland-sessions/$entry.desktop\n"
        '    [ -e "$entry" ] && exec $(sed -n \'s/^Exec=//p\' "$entry")\n'
        "  done\n"
        "fi\n"
    )


def leftovers(before, after, managed=()):
    """Gate Nacre survivors; retain the complete dependency/config diff as evidence."""
    changed = {p: v for p, v in after.items() if before.get(p) != v}
    bad = []
    for path, value in changed.items():
        product = "nacre" in path.lower() or Path(path).is_relative_to(
            "/home/tester/.local/state/bead"
        )
        repo = path == "/etc/pacman.d/nacre-dev.conf"
        backup = path.startswith("/etc/pacman.conf.nacre-backup-")
        if path.startswith("/etc/") and (repo or backup or not product):
            continue
        target = str(value[3]) if len(value) > 3 else ""
        target = posixpath.normpath(str(Path(path).parent / target))
        if (
            path in managed
            or product
            or target.startswith(("/usr/share/nacre", "/usr/lib/nacre"))
        ):
            bad.append(path)
    return changed, bad


def session_problems(journal, failed_user, failed_system, baseline, cores):
    """What a first login must not show: UI errors, panics, tracebacks, new failed units, core dumps."""

    def units(text):
        return {line.split()[0] for line in text.splitlines() if line.strip()}

    marks = ("UI_ERROR", "panicked at", "Traceback (most recent call last)")
    new = units(failed_system) - units(baseline)
    return (
        [mark + " in user journal" for mark in marks if mark in journal]
        + ["failed user unit " + unit for unit in sorted(units(failed_user))]
        + ["failed unit " + unit for unit in sorted(new)]
        + ["core dump: " + line.strip() for line in cores.splitlines() if line.strip()]
    )


def panel_shows(raw, want):
    """Whether a `nacre state` reply has `want` open (launcher, dashboard or an edge menu like control); None is no panel."""
    try:
        state = json.loads(raw)
        # nacrectl ui prints the reply's JSON text as a JSON string.
        if isinstance(state, str):
            state = json.loads(state)
        is_open = state["bead"]["panelOpen"]
        view = (
            "launcher"
            if state["launcher"]
            else "dashboard"
            if state["dashboard"]
            else state["edgeMenu"]
        )
    except (ValueError, TypeError, KeyError):
        raise RuntimeError("Unexpected nacre state: " + raw) from None
    if want is None:
        return is_open is False
    return is_open is True and view == want


def upgrade_source(value):
    """A published repo root stays a URL; anything else is an archive directory."""
    return value.rstrip("/") if re.match(r"https?://", value) else Path(value)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--tier", choices=("lamella", "niri", "hyprland"), required=True
    )
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--packages", type=Path)
    source.add_argument("--repo")
    parser.add_argument("--base", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--lock", type=Path, required=True)
    parser.add_argument(
        "--upgrade-from",
        type=upgrade_source,
        help="older archive directory or published repo URL",
    )
    parser.add_argument(
        "--hw",
        action="store_true",
        help="extra run: a second display card and S3; ends after the first session",
    )
    args = parser.parse_args()
    if args.upgrade_from and not args.packages:
        parser.error("--upgrade-from needs --packages")
    if args.hw and (args.upgrade_from or args.tier == "niri"):
        parser.error("--hw is a fresh lamella or Hyprland run")
    old = args.upgrade_from if isinstance(args.upgrade_from, str) else None
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    rows = []
    vm = None
    stage, started = "prepare", time.monotonic()

    def guest(command, timeout=300, input=None):
        result = run(
            *ssh,
            "bash -o pipefail -ec " + shlex.quote(command),
            timeout=timeout,
            input=input,
        )
        with (out / (stage + ".log")).open("a") as stream:
            stream.write(result)
        return result

    def copy(source, destination, download=False):
        remote = "tester@127.0.0.1:"
        run(
            "scp -q -P",
            port,
            *options,
            remote + source if download else str(source),
            str(destination) if download else remote + destination,
            timeout=180,
        )

    def monitor(*commands, pause=0.0):
        """Send QMP commands on the VM's own monitor; the last reply's return value."""
        with socket.socket(socket.AF_UNIX) as sock:
            sock.connect(str(out / "qmp.sock"))
            stream = sock.makefile("rw")
            stream.readline()
            for command in ({"execute": "qmp_capabilities"}, *commands):
                stream.write(json.dumps(command) + "\n")
                stream.flush()
                while "return" not in (reply := json.loads(stream.readline())):
                    if "error" in reply:
                        raise RuntimeError("QMP: " + reply["error"]["desc"])
                time.sleep(pause)
        return reply["return"]

    def keys(*combos):
        """Press each combo (QMP qcodes, space-separated) on the VM's own keyboard."""
        monitor(
            *(
                {
                    "execute": "send-key",
                    "arguments": {
                        "keys": [
                            {"type": "qcode", "data": key} for key in combo.split()
                        ]
                    },
                }
                for combo in combos
            ),
            pause=0.2,
        )

    # The session lock: Clasp since v0.1, hyprlock as its fallback.
    def shown():
        """Whether a capture shows the magenta marker window (no lock covers it)."""
        share = guest(
            ENVIRONMENT
            + "grim -t ppm - | python -c "
            + shlex.quote(
                "import sys; d = sys.stdin.buffer.read().split(b'\\n', 3)[3]; print("
                "sum(d[i:i + 3] == b'\\xff\\x00\\xff' for i in range(0, len(d), 3)) * 100 // (len(d) // 3))"
            )
        )
        return int(share) > 0

    def covered(event, locker="clasp"):
        if not guest(f"pgrep -x {locker} || true").strip() or shown():
            raise RuntimeError(event + " uncovered the locked session")

    def lock(trigger, event, locker="clasp"):
        trigger()
        if not guest(
            f"for i in $(seq 20); do pgrep -x {locker} && break; sleep 0.5; done; true"
        ).strip():
            raise RuntimeError(f"{event} did not start {locker}")
        time.sleep(2)

    def unlock(*typed, locker="clasp"):
        keys(*typed, "ret")
        state = guest(
            f"for i in $(seq 20); do pgrep -x {locker} >/dev/null || break; sleep 0.5; done;"
            f" sleep 3; pgrep -x {locker} >/dev/null && echo locked || echo unlocked"
        )
        if state.strip() != "unlocked":
            log = guest(f"journalctl -b --no-pager -o cat -t {locker} -n 20 || true")
            raise RuntimeError(f"{locker} did not take the password\n{log}")

    def halves():
        """The capture's width and height, and the marker's share (%) of each half."""
        reply = guest(
            ENVIRONMENT
            + "grim -t ppm - | python -c "
            + shlex.quote(
                "import sys; h = sys.stdin.buffer.read().split(b'\\n', 3)\n"
                "w, t = map(int, h[1].split()); d = h[3]; m = [0, 0]\n"
                "for y in range(0, t, 4):\n"
                "    for x in range(0, w, 4):\n"
                "        i = (y * w + x) * 3\n"
                "        m[x * 2 // w] += d[i:i + 3] == b'\\xff\\x00\\xff'\n"
                "n = max(1, (w // 4) * (t // 4) // 2)\n"
                "print(w, t, m[0] * 100 // n, m[1] * 100 // n)"
            )
        )
        return [int(value) for value in reply.split()]

    def hardware():
        """--hw: Super+L covers both outputs (Hyprland drives the second card; niri cannot
        here: NoSupportedPlaneFormat), then a real suspend locks and the QMP wake keeps it.
        Last in its run: after a resume the VM's GPU has lost its buffers."""
        if args.tier == "hyprland":
            guest(
                ENVIRONMENT
                + """hyprctl dispatch 'hl.dsp.focus({direction="right"})'; """
                + f"setsid -f {MARKER} >/dev/null 2>&1 </dev/null; sleep 4"
            )
            width, height, left, right = halves()
            if width < 2 * height or not (left and right):
                raise RuntimeError(
                    f"Two outputs with a marker each: {width}x{height}, {left}/{right}%"
                )
            lock(lambda: keys("meta_l l"), "Super+L on two outputs")
            if any(halves()[2:]):
                raise RuntimeError("The lock left an output uncovered")
            unlock(*"lockpw42")
        guest("sudo systemd-run --on-active=2 systemctl suspend")
        deadline = time.monotonic() + 60
        while monitor({"execute": "query-status"})["status"] != "suspended":
            if time.monotonic() > deadline:
                raise RuntimeError("The guest did not suspend")
            time.sleep(2)
        time.sleep(5)
        monitor({"execute": "system_wakeup"})
        deadline = time.monotonic() + 120
        while True:
            try:
                guest("true", timeout=15)
                break
            except subprocess.SubprocessError as error:
                if time.monotonic() > deadline:
                    raise RuntimeError("No ssh after the wake") from error
                time.sleep(3)
        time.sleep(3)
        covered("The resume")
        unlock(*"lockpw42")

    def finish(name=None):
        nonlocal stage, started
        rows.append((stage, "PASS", time.monotonic() - started))
        stage, started = name, time.monotonic()

    def inventory(label):
        data = json.loads(guest("sudo python -c " + shlex.quote(INVENTORY)))
        (out / (label + ".json")).write_text(json.dumps(data, indent=2))
        (out / (label + "-packages.txt")).write_text(guest("pacman -Qq"))
        return data

    def publish(packages):
        """(Re)build the guest repository from one archive set, same name and key."""
        archives = sorted(packages.resolve().rglob("*.pkg.tar.zst"))
        if not archives:
            raise ValueError("No package archives")
        guest("rm -rf /tmp/repository/arch; mkdir -p /tmp/repository/arch/dev/x86_64")
        for archive in archives:
            if not archive.name.startswith(("nacre-debug-", "python-orient-colors-")):
                copy(archive, "/tmp/repository/arch/dev/x86_64/")
        guest("""export GNUPGHOME=/tmp/repo-key
 cd /tmp/repository/arch/dev/x86_64
 for p in *.pkg.tar.zst; do gpg --batch --detach-sign "$p"; done
 repo-add --sign nacre-dev.db.tar.gz *.pkg.tar.zst
""")

    def wallpaper(screenshot, since):
        """Every output committed a wallpaper, and the bare desktop shows the default picture."""
        windows = (
            "hyprctl -j clients"
            if args.tier == "hyprland"
            else MSG.get(args.tier, args.tier) + " msg --json windows"
        )
        log = guest(
            ENVIRONMENT
            + "shell=$(systemctl --user show -p MainPID --value nacre-shell.service); "
            # Welcome and Hyprland's news cover the desktop.
            f"for p in $({windows} | jq -r '.[].pid' | sort -u); do [ $p = $shell ] || kill $p || :; done; sleep 3; "
            f"journalctl --user -b -u nacre-shell.service -u nacre-daemon.service --no-pager {since} | {{ grep -E 'WALLPAPER_|Wallpaper refused|decod' || :; }} | tail -200; "
            "timeout 3 nacrectl watch wallpaper.active || :; "
            "namei -l $(cat ~/.local/state/nacre/wallpaper/last.txt) || :"
        )
        (
            out / screenshot.replace("screenshot", "wallpaper").replace(".png", ".log")
        ).write_text(log)
        created, committed = (
            set(re.findall(rf"WALLPAPER_SURFACE_{what} output=(\S+)", log))
            for what in ("CREATED", "COMMITTED")
        )
        difference = float(
            guest(ENVIRONMENT + "python - <<'PY'\n" + RESEMBLANCE + "PY")
        )
        guest(ENVIRONMENT + "grim /tmp/screenshot.png")
        copy(
            "/tmp/screenshot.png",
            out / screenshot.replace("screenshot", "wallpaper"),
            download=True,
        )
        print(f"wallpaper {screenshot}: difference {difference}")
        if not created or created - committed:
            raise RuntimeError(
                f"No wallpaper committed on {sorted(created - committed) or 'any output'}"
            )
        if difference >= 20:  # The picture measures about 6, a grey desktop 48.
            raise RuntimeError(
                f"The desktop does not show the wallpaper (difference {difference})"
            )

    def launcher():
        """The panel apps open (docked) from their launcher entries, the user's way, and close again."""

        def say(name, *words):
            print("REPORT launcher", name + ":", *words, flush=True)

        state = "nacrectl ui nacre state"

        def panel(want):
            """Bead's panel state, given 10 s to show `want`, and whether it does."""
            for _ in range(10):
                raw = guest(ENVIRONMENT + state).strip()
                if panel_shows(raw, want):
                    return True, raw
                time.sleep(1)
            return False, raw

        def opened(name, how, want):
            done, raw = panel(want)
            say(name, how, "->", raw)
            if not done:
                raise RuntimeError(f"{how} did not open {want}: {raw}")

        def shut(name):
            if panel_shows(guest(ENVIRONMENT + state).strip(), None):
                return
            keys("esc")
            if not panel(None)[0]:
                say("harness", name, "stayed open after Escape; nacre close")
                guest(ENVIRONMENT + "nacrectl ui nacre close")
            done, raw = panel(None)
            if not done:
                raise RuntimeError(f"The {name} panel did not close: {raw}")

        *found, components = guest(ENVIRONMENT + APP_ENTRIES).split()
        names = {Path(path).name: path for path in found}
        say("entries", *found or ["none"], components)
        for entry in ("nacre-dashboard.desktop", "nacre-control-centre.desktop"):
            if entry not in names:
                raise RuntimeError(f"No visible {entry} among {found}")
        if '"ai"' in components or not components.endswith("]"):
            say("harness", "AI chat's absence is not judged on", components)
        elif "nacre-ai-chat.desktop" in names:
            raise RuntimeError(
                "AI chat is listed without the ai component: "
                + names["nacre-ai-chat.desktop"]
            )
        shut("previous")
        how = guest(
            ENVIRONMENT
            + "if command -v gtk-launch >/dev/null; then echo gtk-launch nacre-dashboard; "
            + f"else sed -n 's/^Exec=//p' {names['nacre-dashboard.desktop']}; fi"
        ).strip()
        guest(ENVIRONMENT + how)
        opened("dashboard", how, "dashboard")
        shut("Dashboard")
        keys("meta_l spc")
        opened("launcher", "Super+Space", "launcher")
        keys(*"control", "spc", *"centre")
        time.sleep(1)
        keys("ret")
        opened("control-centre", "Super+Space, 'control centre', Enter", "control")
        shut("Control centre")

    def session(screenshot, restart="", strict=True):
        """Start the tty1 session, then require outputs, the shell and a real image.

        strict also fails on panics, tracebacks, failed units and core dumps. The
        older package set an upgrade starts from only needs outputs and no UI_ERROR:
        r406's QML shell no longer starts on current Arch Qt (2026-11-29)."""
        guest(f"""touch /tmp/start-session; {restart}
date +%s > /tmp/session-start
sudo systemctl daemon-reload; sudo systemctl restart getty@tty1.service
for i in $(seq 60); do systemctl --user is-active --quiet nacre-shell.service && break; sleep 2; done
systemctl --user is-active nacre-shell.service
""")
        pid = guest("systemctl --user show -p MainPID --value nacre-shell.service")
        time.sleep(10)
        command = (
            "hyprctl -j monitors"
            if args.tier == "hyprland"
            else MSG.get(args.tier, args.tier) + " msg --json outputs"
        )
        outputs = json.loads(guest(ENVIRONMENT + command))
        if not outputs:
            raise RuntimeError("Empty compositor outputs")
        since = "--since @" + guest("cat /tmp/session-start").strip()
        journal = guest("journalctl --user -b --no-pager " + since)
        if not strict:
            problems = ["UI_ERROR in user journal"] if "UI_ERROR" in journal else []
        else:
            problems = session_problems(
                journal,
                guest("systemctl --user --failed --no-legend --plain"),
                guest("systemctl --failed --no-legend --plain"),
                baseline,
                guest(
                    f"sudo coredumpctl --no-pager --no-legend {since} list 2>/dev/null || true"
                ),
            )
        if problems:
            # The failed units' own status and last lines, for failure.txt.
            status = guest(
                "systemctl --user --failed --no-legend --plain | cut -d' ' -f1"
                " | xargs -r systemctl --user status --no-pager -n 30 || true"
            )
            raise RuntimeError(
                "First-login problems: " + "; ".join(problems) + "\n" + status
            )
        guest(ENVIRONMENT + "grim /tmp/screenshot.png")
        copy("/tmp/screenshot.png", out / screenshot, download=True)
        if not strict:
            return
        guest(
            "python - <<'PY'\n"
            "from pathlib import Path\n"
            "import struct, zlib\n"
            "data = Path('/tmp/screenshot.png').read_bytes()\n"
            "assert data.startswith(b'\\x89PNG\\r\\n\\x1a\\n')\n"
            "width, height = struct.unpack('>II', data[16:24])\n"
            "assert width > 1 and height > 1\n"
            "offset, chunks = 8, []\n"
            "while offset < len(data):\n"
            "    size = struct.unpack('>I', data[offset:offset + 4])[0]\n"
            "    kind = data[offset + 4:offset + 8]\n"
            "    if kind == b'IDAT': chunks.append(data[offset + 8:offset + 8 + size])\n"
            "    offset += size + 12\n"
            "pixels = zlib.decompress(b''.join(chunks))\n"
            "assert len(pixels) > height and len(set(pixels)) > 10\n"
            "PY"
        )
        if not args.hw:  # its reference is one output wide
            wallpaper(screenshot, since)
        # Not on --hw: the Welcome tour is still up there (wallpaper() clears the desktop).
        if screenshot == "screenshot.png" and not restart and not args.hw:
            launcher()
        guest("systemctl --user is-active nacre-shell.service")
        now = guest("systemctl --user show -p MainPID --value nacre-shell.service")
        if pid.strip() in ("", "0") or now != pid:
            raise RuntimeError("nacre-shell.service restarted during the session check")
        if args.tier != "hyprland":
            # Screen sharing: niri's portals.conf sends ScreenCast to xdg-desktop-portal-gnome,
            # which answers only when it reaches the compositor's Mutter ScreenCast service.
            sources = guest(
                ENVIRONMENT
                + "busctl --user get-property org.freedesktop.portal.Desktop"
                " /org/freedesktop/portal/desktop org.freedesktop.portal.ScreenCast"
                " AvailableSourceTypes"
            ).split()
            if sources in ([], ["u", "0"]):
                raise RuntimeError("The ScreenCast portal offers no sources")
        if not restart:  # an upgraded session still runs the old autostart (below)
            # Super+V history: the session's own `wl-paste --watch ... store` must have run.
            # wl-copy's forked server keeps stdout/stderr, which holds the ssh channel open.
            guest(
                ENVIRONMENT
                + "echo clip-$$ | wl-copy >/dev/null 2>&1; for _ in $(seq 20); do"
                " cliphist list | grep -q clip-$$ && exit 0; sleep 1; done; exit 1",
                timeout=60,
            )
        # An upgraded session (restart) still runs the old session files until `nacre update`.
        if args.tier in ("lamella", "hyprland") and not restart:
            # Session lock, on the VM keyboard: Super+L locks even with this harness's older
            # ssh sessions open (hypridle's own logind session is one of them). On Lamella
            # (Clasp C0043 F/A/B') an IPC quit and bound keys also do nothing, and the password
            # still unlocks with the bound Super+T and Super+G pressed mid-entry (r3122
            # forwarded binds into it). C/D/E: grabs at lock time, a VT switch and an output
            # coming back must not uncover a magenta marker window (checked with grim).
            guest("echo tester:lockpw42 | sudo chpasswd")
            niri = args.tier == "lamella"
            windows = (
                ENVIRONMENT
                + "lamella msg --json windows | python -c "
                + shlex.quote(
                    "import json,sys; print(sorted(w['id'] for w in json.load(sys.stdin)))"
                )
            )

            if niri:
                # The floating Welcome tour would hide most of the marker; Nacre's kitty config is translucent.
                guest(
                    ENVIRONMENT
                    + "lamella msg action close-window; lamella msg action spawn -- "
                    + MARKER
                    + "; sleep 4"
                )
                if not shown():
                    raise RuntimeError("The marker window is not on screen")
                before, owner = guest(windows), guest("pgrep -o -x lamella")
                # C (also below): a pending color pick is cancelled at lock time.
                guest(
                    ENVIRONMENT
                    + "setsid -f lamella msg pick-color </dev/null >/tmp/pick 2>&1;"
                    " sleep 1; [ ! -s /tmp/pick ]"
                )
            elif strict:
                guest(
                    ENVIRONMENT
                    + f"setsid -f {MARKER} >/dev/null 2>&1 </dev/null; sleep 4"
                )
                if not shown():
                    raise RuntimeError("The marker window is not on screen")

            lock(lambda: keys("meta_l l"), "Super+L")
            if not niri:
                unlock(*"lockpw42")
            else:
                if "No color was picked" not in guest("cat /tmp/pick"):
                    raise RuntimeError("A color pick outlived the lock")
                guest(
                    ENVIRONMENT + "lamella msg action quit --skip-confirmation || true"
                )
                # E: a VT switch away and back keeps the lock.
                keys("ctrl alt f2")
                time.sleep(3)
                keys("ctrl alt f1")
                time.sleep(3)
                covered("A VT switch")
                unlock(
                    "meta_l q",
                    "meta_l shift a",
                    "esc",
                    *"lock",
                    "meta_l t",
                    "meta_l g",
                    *"pw42",
                )
            # Before sleep: hypridle's before_sleep_cmd must lock too. Its PrepareForSleep
            # match has no sender filter, so an emitted signal stands in for a suspend.
            prepare = "busctl emit /org/freedesktop/login1 org.freedesktop.login1.Manager PrepareForSleep b "
            if niri:  # C: the screenshot UI open at lock time is closed, not drawn over the lock.
                guest(ENVIRONMENT + "lamella msg action screenshot; sleep 2")
            lock(
                lambda: guest(prepare + "true; sleep 2; " + prepare + "false"),
                "The sleep signal",
            )
            if niri:
                covered("The screenshot UI")
            unlock(*"lockpw42")
            if niri:
                keys("ret")  # would save a screenshot if its UI were still open
                if guest("sleep 2; ls -A ~/Pictures/Screenshots 2>/dev/null || true"):
                    raise RuntimeError("The screenshot UI outlived the lock")
            if niri and guest("pgrep -o -x lamella || true") != owner:
                raise RuntimeError("An IPC quit ended the locked session")
            if niri and guest(windows) != before:
                raise RuntimeError("A bound key acted while the session was locked")
            if niri:  # D: lock with the only output off; turning it on shows the lock.
                output = "lamella msg output $(lamella msg --json outputs | jq -r 'keys[0]') "
                guest(ENVIRONMENT + output + "off; sleep 2")
                lock(lambda: keys("meta_l l"), "Super+L with no output")
                guest(ENVIRONMENT + output + "on; sleep 3")
                covered("Turning the output on")
                unlock(*"lockpw42")
            if strict:
                # Clasp runs in its own user scope (lock.sh), so restarting hypridle or the
                # daemon keeps it up; a killed lock client leaves the session locked and Super+L
                # takes over.
                lock(lambda: keys("meta_l l"), "Super+L before the restarts")
                scopes = "systemctl --user list-units --no-legend 'nacre-lock-*'"
                if "nacre-lock-" not in guest(ENVIRONMENT + scopes):
                    raise RuntimeError("The lock is not in its own scope")
                # The idle unit Nacre itself restarts (power_policy.rs): its own on Lamella.
                idle = "nacre-niri-lock" if niri else "hypridle"
                for unit in (idle, "nacre-daemon"):
                    guest(
                        ENVIRONMENT
                        + f"systemctl --user restart {unit}.service; sleep 3"
                    )
                    covered(f"Restarting {unit}")
                vendor = guest("systemctl --user is-active hypridle.service || true")
                if niri and vendor.strip() == "active":
                    raise RuntimeError(
                        "The vendor hypridle.service runs beside nacre-niri-lock"
                    )
                guest("sudo pkill -KILL -x clasp; sleep 2")
                if shown():
                    raise RuntimeError("Killing clasp uncovered the locked session")
                lock(lambda: keys("meta_l l"), "Super+L after the kill")
                covered("The takeover")
                unlock(*"lockpw42")
                # Without a working clasp the lock path falls back to hyprlock (v0.1).
                guest("sudo mv /usr/bin/clasp /usr/bin/clasp.gate")
                for event, stub in (
                    ("without clasp", ":"),
                    (
                        "with a failing clasp",
                        "printf '#!/bin/sh\\nexit 1\\n' | sudo tee /usr/bin/clasp >/dev/null; sudo chmod 755 /usr/bin/clasp",
                    ),
                ):
                    guest(stub)
                    lock(lambda: keys("meta_l l"), "Super+L " + event, "hyprlock")
                    covered("The fallback lock", "hyprlock")
                    unlock(*"lockpw42", locker="hyprlock")
                guest("sudo mv -f /usr/bin/clasp.gate /usr/bin/clasp")

    def interrupted(signum, frame):
        raise RuntimeError("Interrupted by signal " + str(signum))

    for sig in (signal.SIGTERM, signal.SIGINT):
        signal.signal(sig, interrupted)
    with args.lock.open("a") as gate, (out / "qemu.log").open("w") as log:
        fcntl.flock(gate, fcntl.LOCK_EX)
        try:
            key = out / "ssh-key"
            run("ssh-keygen -q -t ed25519 -N '' -f", key)
            seed = out / "user-data"
            seed.write_text(f"""#cloud-config
users:
  - name: tester
    groups: [wheel]
    shell: /bin/bash
    sudo: ["ALL=(ALL) NOPASSWD:ALL"]
    ssh_authorized_keys:
      - {key.with_suffix(".pub").read_text().strip()}
ssh_pwauth: false
bootcmd:
  - [systemctl, enable, sshd]
""")
            (out / "meta-data").write_text(f"instance-id: n0401-{args.tier}\n")
            run("cloud-localds", out / "seed.iso", seed, out / "meta-data")
            base, disk = args.base.resolve(), out / "overlay.qcow2"
            run("qemu-img create -f qcow2 -F qcow2 -b", base, disk, "20G")
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                port = sock.getsockname()[1]
            options = shlex.split(
                "-o BatchMode=yes -o StrictHostKeyChecking=no -o ConnectTimeout=3"
            )
            hosts = f"UserKnownHostsFile={out}/known-hosts"
            options += ["-i", str(key), "-o", hosts]
            ssh = ["ssh", "-p", str(port), *options, "tester@127.0.0.1"]
            q = shlex.quote
            hardware_options = " -device virtio-gpu-pci -global ICH9-LPC.disable_s3=0"
            command = f"""{QEMU}{hardware_options if args.hw else ""}
 -drive {q(f"file={out}/overlay.qcow2,if=virtio,format=qcow2")}
 -drive {q(f"file={out}/seed.iso,media=cdrom,readonly=on")}
 -netdev user,id=net0,hostfwd=tcp:127.0.0.1:{port}-:22
 -serial {q(f"file:{out}/serial.log")}
 -qmp {q(f"unix:{out}/qmp.sock,server=on,wait=off")}
"""
            vm = subprocess.Popen(
                shlex.split(command), stdout=log, stderr=subprocess.STDOUT
            )
            (out / "vm.pid").write_text(str(vm.pid))
            deadline = time.monotonic() + 300
            while True:
                if vm.poll() is not None:
                    raise RuntimeError("QEMU exited; see qemu.log")
                try:
                    guest("cloud-init status --wait", timeout=15)
                    break
                except (subprocess.SubprocessError, TimeoutError) as error:
                    if time.monotonic() > deadline:
                        raise RuntimeError(
                            "SSH/cloud-init deadline exceeded"
                        ) from error
                    time.sleep(5)
            finish("inventory")
            # Harness fixtures live outside HOME, apart from this pre-baselined profile.
            guest("cat > ~/.bash_profile", input=login_profile(args.tier))
            guest("""sudo mkdir -p /etc/systemd/system/getty@tty1.service.d
printf '[Service]\\nExecStart=\\nExecStart=-/usr/bin/agetty --autologin tester --noclear %%I linux\\n' | sudo tee /etc/systemd/system/getty@tty1.service.d/vm-gate.conf
""")
            guest("""sudo sed -i -E 's/^#?ParallelDownloads.*/ParallelDownloads = 1/' /etc/pacman.conf
printf '%s\\n' 'Server = https://mirror.osbeck.com/archlinux/$repo/os/$arch' 'Server = https://geo.mirror.pkgbuild.com/$repo/os/$arch' | sudo tee /etc/pacman.d/mirrorlist
""")
            before = inventory("before")
            # Units the bare image already fails are not Nacre's (session_problems).
            baseline = guest("systemctl --failed --no-legend --plain")
            finish("repository")
            url = old or (
                args.repo.rstrip("/") if args.repo else "http://127.0.0.1:8080"
            )
            if args.packages:
                guest("mkdir -p /tmp/repo-key; chmod 700 /tmp/repo-key")
                fingerprint = guest("""export GNUPGHOME=/tmp/repo-key
 gpg --batch --pinentry-mode loopback --passphrase '' --quick-generate-key 'VM gate <vm@example.invalid>' ed25519 sign 1d
 gpg --batch --with-colons --list-secret-keys | awk -F: '$1=="fpr" {print $10; exit}'
""").splitlines()[-1]
                publish(args.packages if old else args.upgrade_from or args.packages)
                guest("""GNUPGHOME=/tmp/repo-key gpg --armor --export > /tmp/repository/nacre-repo.asc
 nohup python -m http.server 8080 --bind 127.0.0.1 --directory /tmp/repository </dev/null >/tmp/repo-http.log 2>&1 & echo $! >/tmp/repo-http.pid
""")
            if args.packages and not old:
                bootstrap = render_bootstrap(ROOT).replace(FINGERPRINT, fingerprint)
            else:
                with urlopen(url + "/install-arch.sh", timeout=60) as response:
                    bootstrap = response.read().decode()
            bootstrap = bootstrap.replace(PUBLIC, url)
            if url.startswith("http://"):
                bootstrap = bootstrap.replace("--proto '=https'", "--proto '=http'")
            guest("cat > /tmp/install-arch.sh", input=bootstrap)
            finish("bootstrap-plan")
            guest("bash /tmp/install-arch.sh --plan")
            finish("bootstrap-install")
            # The final interactive setup refuses stdin; only that known exit is accepted.
            guest(
                "rc=0; printf 'y\\n' | bash /tmp/install-arch.sh >/tmp/bootstrap.log 2>&1 || rc=$?; "
                "cat /tmp/bootstrap.log; [ $rc -eq 0 ] || { [ $rc -eq 2 ] && "
                "grep -q 'non-interactive setup requires --plan or --yes' /tmp/bootstrap.log; }; pacman -Q nacre",
                timeout=600,
            )
            guest("sudo pacman-key --list-keys " + FINGERPRINT)  # from nacre-keyring
            finish("setup")
            compositor = args.tier
            if compositor == "lamella":
                compositor = guest(
                    "pacman -Si lamella >/dev/null 2>&1 && echo lamella || echo nacre-niri"
                ).strip()
            setup = f"printf 'y\\n' | nacre setup --non-interactive --profile default --layout us --compositor {compositor} --yes --install-deps"
            guest(setup, timeout=600)

            def managed_files():
                return [
                    "/home/tester/" + line.split("\t")[1].removeprefix("~/")
                    for line in guest("nacre status --files").splitlines()
                    if "\t~/" in line
                ]

            managed = [] if old else managed_files()  # r406 has no `status --files`
            finish("session")
            session("screenshot.png", strict=not args.upgrade_from)
            if args.hw:
                finish("hardware")
                hardware()
                finish()
                return 0
            if args.upgrade_from:
                finish("upgrade")
                edit = "/home/tester/" + USER_EDIT[args.tier]
                # r406 may not seed the file; the published path logs a SKIP instead.
                editable = (
                    guest(f"test -e {edit} && echo yes || true").strip() == "yes"
                    if old
                    else True
                )
                if not editable:
                    print("SKIP: user edit target absent in the old install: " + edit)
                elif not old and edit not in managed:
                    raise RuntimeError("Edit target is not a managed file: " + edit)
                else:
                    comment = "//" if edit.endswith(".kdl") else "#"
                    guest(
                        f"echo '{comment} vm-gate user edit' >> {edit}; sha256sum {edit} >/tmp/edit.sha256"
                    )
                version = next(
                    m[1]
                    for p in args.packages.rglob("nacre-*.pkg.tar.zst")
                    if (
                        m := re.fullmatch(
                            r"nacre-(\d[^-]*-\d+)-x86_64\.pkg\.tar\.zst", p.name
                        )
                    )
                )

                def check_installed():
                    installed = guest("pacman -Q nacre").strip()
                    if installed != "nacre " + version:
                        raise RuntimeError(f"{installed}, not nacre {version}")

                def update():
                    return guest(
                        ENVIRONMENT + "python - <<'PY'\n" + UPDATE + "PY", timeout=1200
                    )

                def reviewed(transcript):
                    if f"compositor={args.tier};" not in transcript:
                        raise RuntimeError("Setup review chose another compositor")

                if old:
                    # Like a user: the old installer's own repo section, now served by the guest.
                    guest(
                        "sudo sed -i 's|^Server = .*|Server = http://127.0.0.1:8080/arch/dev/$arch|' /etc/pacman.d/nacre-dev.conf\n"
                        "sudo pacman-key --add /tmp/repository/nacre-repo.asc\n"
                        f"sudo pacman-key --lsign-key {fingerprint}\n"
                        "sudo pacman -Syu --noconfirm",
                        timeout=1800,
                    )
                    check_installed()
                    finish("upgrade-session")
                    session("screenshot-upgrade.png", "uwsm stop;")
                    managed = managed_files()
                    finish("upgrade-update")
                    transcript = update()
                    if "Update complete" not in transcript:
                        raise RuntimeError("nacre update did not run the updater")
                    reviewed(transcript)
                    session("screenshot-updated.png", "uwsm stop;")
                    if args.tier == "hyprland":  # r406 locked with hyprlock
                        # r406's own session returns before the lock checks set it.
                        guest("echo tester:lockpw42 | sudo chpasswd")
                        lock(
                            lambda: keys("meta_l l"),
                            "Super+L after the update",
                            "clasp",
                        )
                        unlock(*"lockpw42", locker="clasp")
                else:
                    publish(args.packages)
                    transcript = update()
                    # The outcome, not the exit status, proves the update ran.
                    check_installed()
                    if not re.search(
                        rf"^nacre \S+ -> {re.escape(version)}\s*$", transcript, re.M
                    ):
                        raise RuntimeError("Update summary lacks nacre -> " + version)
                    reviewed(transcript)
                    finish("upgrade-session")
                    session("screenshot-upgrade.png", "uwsm stop;")
                if editable:
                    guest("sha256sum -c /tmp/edit.sha256")  # The user edit survived.
            finish("rollback")
            # Snapshots only list the Bead copies: rolling back past a second build starts the
            # first copy again and removes the second one.
            dropin = (
                "~/.config/systemd/user/nacre-shell.service.d/60-nacre-ui-shell.conf"
            )
            selected = (
                f"grep -o '/home/tester/.local/share/nacre/bead/[0-9a-f]*/' {dropin}"
            )
            first = guest(selected).strip()
            extra = "/usr/lib/nacre/ui-shell/shell/vm-gate-second-build"
            guest(
                "rm /tmp/start-session; uwsm stop; sudo systemctl stop getty@tty1.service; "
                f"sudo touch {extra}; {setup}; sudo rm {extra}",
                timeout=600,
            )
            second = guest(selected).strip()
            release = guest(
                "jq -r .release ~/.local/state/nacre/releases/current.json"
            ).strip()
            guest("du -sh " + release)  # The snapshot's size, in rollback.log.
            entries = json.loads(guest(f"cat {release}/release.json"))["entries"]
            if any(e["path"].endswith("/.local/share/nacre/bead") for e in entries):
                raise RuntimeError("The release snapshot copies the Bead builds")
            if second == first:
                raise RuntimeError("The second Bead build was not selected")
            guest("nacre rollback; systemctl --user daemon-reload")
            if guest(selected).strip() != first:
                raise RuntimeError("The rollback did not restore the first drop-in")
            if guest(f"test ! -e {second} || echo kept"):
                raise RuntimeError("The rollback kept the second Bead copy")
            if "ok" not in guest(
                f"{first}launch check >/dev/null 2>&1 && echo ok || :"
            ):
                raise RuntimeError("The restored drop-in starts a missing Bead copy")
            session("screenshot-rollback.png", ":;")
            shell = "$(systemctl --user show -p MainPID --value nacre-shell.service)"
            if not guest(f"readlink /proc/{shell}/exe").startswith(first):
                raise RuntimeError(
                    "The shell did not start from the rolled-back Bead copy"
                )
            finish("old-record")
            # A wallpaper record from before the vivid palette roles (30 November) must still be drawn.
            guest(
                "python - <<'PY'\n"
                "import json\n"
                "from pathlib import Path\n"
                "record = Path.home() / '.local/state/nacre/presentation.json'\n"
                "data = json.loads(record.read_text())\n"
                "roles = ('primaryVivid', 'secondaryVivid', 'tertiaryVivid', 'onPrimaryVivid')\n"
                "assert all(role in data['colours'] for role in roles), 'the record has no vivid roles'\n"
                "for role in roles: del data['colours'][role]\n"
                "record.write_text(json.dumps(data))\n"
                "PY\n"
                "systemctl --user restart nacre-daemon.service"
            )
            session("screenshot-old-record.png", "uwsm stop;")
            finish("update")
            update = guest(
                "nacre --help 2>&1 | grep -qw update || echo 'SKIP: update absent in candidate'"
            )
            # Nothing pending: the updater must still run to its end (exit 0 alone proves nothing).
            if "SKIP" not in update and "Update complete" not in guest(
                ENVIRONMENT + "python - <<'PY'\n" + UPDATE + "PY", timeout=1200
            ):
                raise RuntimeError("nacre update did not run the updater")
            active = guest(
                ENVIRONMENT
                + "systemctl --user is-active nacre-daemon.socket nacre-daemon.service nacre-shell.service || true"
            )
            if active.split() != ["active"] * 3:
                raise RuntimeError("Daemon or shell inactive after update: " + active)
            # The default profile keeps AUR review on.
            guest(
                "~/.local/share/nacre/shell/tools/nacre-helper aur-review policy"
                " | tee /dev/stderr | jq -e '.mode == \"required\"'"
            )
            finish("uninstall")
            if "SKIP: update absent" in update:
                rows[-1] = (rows[-1][0], "SKIP", rows[-1][2])
            guest(
                "rm /tmp/start-session; uwsm stop; sudo systemctl stop getty@tty1.service; "
                "nacre uninstall --plan; nacre uninstall --purge --yes; systemctl --user daemon-reload"
            )
            finish("package-removal")
            guest(
                f"pacman -Qq | grep -E {PACKAGES} | xargs -r sudo pacman -Rns --noconfirm",
                timeout=300,
            )
            guest(
                f"pacman -Qq >/tmp/packages-after; ! grep -E {PACKAGES} /tmp/packages-after"
            )
            finish("leftovers")
            after = inventory("after")
            changed, bad = leftovers(before, after, managed)
            (out / "inventory-diff.json").write_text(json.dumps(changed, indent=2))
            if bad:
                raise RuntimeError("Nacre leftovers: " + ", ".join(bad))
            finish()
        except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
            rows.append((stage, "FAIL", time.monotonic() - started))
            detail = getattr(error.__cause__ or error, "stdout", "") or ""
            (out / "failure.txt").write_text(f"{error}\n{detail}")
        finally:
            if vm is not None and vm.poll() is None:
                vm.terminate()  # Only the exact process this invocation started.
                try:
                    vm.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    vm.kill()
                    vm.wait()
            table = "Stage                 Result  Seconds\n" + "\n".join(
                f"{name:21} {result:6} {seconds:7.1f}" for name, result, seconds in rows
            )
            print(table)
            (out / "stages.txt").write_text(table + "\n")
    return int(any(result == "FAIL" for _, result, _ in rows))


if __name__ == "__main__":
    raise SystemExit(main())
