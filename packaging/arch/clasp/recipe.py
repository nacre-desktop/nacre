#!/usr/bin/env python3
"""Stage Clasp's own Arch recipe (the v0.1 lock screen) at the reviewed commit."""

import argparse
from pathlib import Path
import subprocess
import tempfile

# Clasp 0.1.0, reviewed by the Bead lead.
SOURCE = "29d9c75b1ef76cefa02ef2b4e453b88165da2a44"
URL = "https://github.com/nacre-desktop/clasp.git"


def stage(repository, output):
    output = Path(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    recipe = subprocess.check_output(
        ["git", "-C", str(repository), "show", f"{SOURCE}:packaging/arch/PKGBUILD"]
    )
    # Clasp's recipe takes its commit from CLASP_COMMIT; a staged copy carries it.
    output.write_bytes(f"CLASP_COMMIT={SOURCE}\n".encode() + recipe)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clasp-root", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.clasp_root:
        stage(args.clasp_root, args.output)
    else:
        with tempfile.TemporaryDirectory() as folder:
            subprocess.run(
                ["git", "clone", "--bare", "--filter=blob:none", URL, folder],
                check=True,
            )
            stage(folder, args.output)
