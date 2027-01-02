#!/usr/bin/env python3
"""Stage the pinned fork's own Arch recipe and its companion source files."""

import argparse
from pathlib import Path
import subprocess
import tempfile

SOURCE = "54a963f6418cd1e8579aa213db08765eae48f7ed"  # nacre r3156 (r3145 plus: zbus 5.19.3, unnamed stacks are "Stack N", a held key turns the view of all desks evenly, the overview shows one desk, and a saved desk no longer replaces the main one at login)
URL = "https://github.com/nacre-desktop/lamella.git"
FILES = ("PKGBUILD", "lamella-session", "lamella.desktop", "lamella.install")


def stage(repository, output):
    output = Path(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    for name in FILES:
        content = subprocess.check_output(
            ["git", "-C", str(repository), "show", f"{SOURCE}:packaging/arch/{name}"]
        )
        if name == "PKGBUILD":
            # The fork supports _commit for standalone recipe copies.
            content = f"_commit={SOURCE}\n".encode() + content
        (output if name == "PKGBUILD" else output.with_name(name)).write_bytes(content)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fork-root", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.fork_root:
        stage(args.fork_root, args.output)
    else:
        with tempfile.TemporaryDirectory() as folder:
            subprocess.run(
                ["git", "clone", "--bare", "--filter=blob:none", URL, folder],
                check=True,
            )
            stage(folder, args.output)
