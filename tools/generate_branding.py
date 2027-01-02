#!/usr/bin/env python3
"""Developer-only: copy the Nacre artwork into every surface that carries its own copy; never installed.

The masters are nacre/shell-tools/branding/*.svg and *.svg.in. Run --build after editing one; --check
only reports the copies that differ.
"""

import json
import os
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
if (HERE.parent / "nacre/shell-tools").is_dir():
    HERE = HERE.parent / "nacre/shell-tools"
sys.path.insert(0, str(HERE))
from nacre_native_palette import _call  # noqa: E402

os.environ["NACRE_HELPER_TOOLS"] = str(HERE)
# shell/dashboard, shell/bar and shell/welcome link to the shell/ui copy.
SHELL = {
    "ui/assets/nacre-logo": "full",
    "settings/assets/nacre-logo": "settings-full",
    "colors/assets/nacre-colors": "colors-full",
    "widgets/app/assets/nacre-widgets": "widgets-full",
    "chat/assets/nacre-ai": "ai-full",
    "notifications/fallback": "notifications-compact",
}
# The Brain page has the palette as CSS variables and mixes the faces in the browser.
WEB = {
    "primary": "accent",
    "primaryVivid": "accent",
    "secondary": "secondary",
    "tertiary": "tertiary",
    "primaryFixed": "logo-highlight",
    "onSurface": "text",
}


def web_color(token):
    def role(name):
        return f"var(--{WEB[name]})"

    def mix(a, b, amount):
        share = round(float(amount) * 100)
        return a if a == b or not share else f"color-mix(in srgb,{a},{b} {share}%)"

    parts = token.split("|")
    if parts[0] != "fold":
        return mix(role(parts[0]), role(parts[1]), parts[2])
    face, light = mix(role(parts[1]), role(parts[2]), parts[3]), float(parts[4])
    if light < 0:
        return mix(face, "#0c0a10", -light * 1.6)
    return f"light-dark({mix(face, '#fff', light / 2)},{mix(face, '#fff', light)})"


def build(root):
    values = _call("branding", "templates")
    outputs = {
        root / "shell" / f"{name}.themed.svg": values[variant] + "\n"
        for name, variant in SHELL.items()
    }
    login = root / "nacre/login/LogoData.js"
    outputs[login] = re.sub(
        r"^var template = .*$",
        lambda _: "var template = " + json.dumps(values["full"]) + ";",
        login.read_text(),
        count=1,
        flags=re.M,
    )
    web = root / "brain/web/index.html"
    opening, inner = values["brain-compact"].split(">", 1)
    inner = re.sub(
        r"@([^@]+)@", lambda m: web_color(m[1]), inner.rsplit("</svg>", 1)[0]
    )
    box = re.search(r'viewBox="([^"]+)"', opening)[1]
    symbol = f'<symbol id="nacre" viewBox="{box}" stroke="none">{inner}</symbol>'
    page, count = re.subn(
        r'<symbol id="nacre".*?</symbol>',
        lambda _: symbol,
        web.read_text(),
        count=1,
        flags=re.S,
    )
    if not count:
        raise RuntimeError("The Brain page has no logo symbol")
    outputs[web] = page
    return outputs


def main():
    if sys.argv[1:] not in (["--build"], ["--check"]):
        raise SystemExit("usage: generate_branding.py --build | --check")
    root = HERE.parents[1]
    stale = {
        path: text
        for path, text in build(root).items()
        if not path.is_file() or path.read_text() != text
    }
    for path, text in stale.items():
        if sys.argv[1] == "--build":
            path.write_text(text)
        print(path.relative_to(root))
    return int(sys.argv[1] == "--check" and bool(stale))


if __name__ == "__main__":
    raise SystemExit(main())
