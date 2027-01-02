"""Approved artwork stays one source across small, colored and raster outputs."""

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from xml.etree import ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
from PIL import ImageChops
import native_branding as brand


class NacreBrandingTests(unittest.TestCase):
    def test_batched_vector_publication_matches_individual_role_rendering(self):
        colors = json.loads((ROOT / "reference-style.json").read_text())["colours"]
        patterns, roles = brand.templates(), brand.role_colors(colors)
        for variant, template in patterns.items():
            self.assertEqual(
                brand.paint_svg(template, roles), brand.svg(False, colors, variant)
            )

    def test_master_is_the_exact_approved_artwork(self):
        self.assertEqual(
            hashlib.sha256(brand.MASTER.read_bytes()).hexdigest(),
            "f807febd98df2055898e7ec86bf9bc870552af66eec0c9b616cd3f517d5fa12f",
        )
        master = ET.fromstring(brand.MASTER.read_text())
        symbolic = ET.fromstring(brand.templates()["symbolic"])
        kinds = [node.get("class") for node in master if node.get("class")]
        self.assertEqual(kinds, ["shaded", "lit"] * 4 + ["pearl", "pearl"])
        self.assertEqual(len(symbolic), len(kinds))
        self.assertEqual(
            [node.get("fill-opacity") for node in symbolic],
            [".5" if kind == "shaded" else None for kind in kinds],
        )
        self.assertFalse(
            any(n.tag.endswith(("script", "animate", "image")) for n in master.iter())
        )

    def test_every_copy_of_the_artwork_is_current(self):
        result = subprocess.run(
            [sys.executable, str(ROOT.parents[1] / "tools/generate_branding.py")]
            + ["--check"],
            capture_output=True,
            text=True,
        )
        self.assertEqual((result.returncode, result.stdout), (0, ""), result.stderr)

    def test_folds_stay_apart_in_light_dark_pale_and_grey(self):
        for bg, fg in [
            ("101014", "f4f1ef"),
            ("fff3df", "161310"),
            ("777777", "ffffff"),
        ]:
            for accent in ("818181", "fefeee", "222233", "ec6631", "ace4be"):
                colors = dict(
                    surface=bg,
                    frame=bg,
                    onSurface=fg,
                    primary=accent,
                    secondary="b0b4d8",
                    tertiary="ceb9c7",
                    primaryFixed="ffffff",
                )
                roles = brand.role_colors(colors)
                a, b = sorted((brand.luminance(roles["mark"]), brand.luminance(bg)))
                self.assertGreaterEqual((b + 0.05) / (a + 0.05), 3.4)
                art = ET.fromstring(brand.svg(False, colors, "compact"))
                faces = [
                    brand.luminance(node.get("fill"))
                    for node in art
                    if node.get("class") in ("lit", "shaded")
                ]
                for shaded, lit in zip(faces[::2], faces[1::2], strict=True):
                    self.assertGreater((lit + 0.05) / (shaded + 0.05), 1.3)
                self.assertNotIn("@", brand.svg(False, colors, "compact"))

    @unittest.skipUnless(
        shutil.which("rsvg-convert"), "Native SVG rasterizer unavailable"
    )
    def test_small_and_large_assets_keep_alpha_and_viewbox(self):
        colors = dict(
            primary="ce5483",
            secondary="7ea4da",
            tertiary="69babc",
            primaryFixed="f3e1ea",
            surface="12121a",
            onSurface="eeeef4",
        )
        for variant in brand.templates():
            source = brand.svg(False, colors, variant)
            self.assertEqual(ET.fromstring(source).get("viewBox"), brand.VIEWBOX)
            for size in (16, 26, 30, 48, 256, 512):
                image = brand.raster(source, size)
                self.assertEqual(image.size, (size, size))
                self.assertIsNotNone(image.getbbox())
                for corner in (
                    (0, 0),
                    (size - 1, 0),
                    (0, size - 1),
                    (size - 1, size - 1),
                ):
                    self.assertEqual(image.getpixel(corner)[3], 0)

    def test_qt_javascript_color_binding_agrees_with_publisher(self):
        node = shutil.which("node")
        command = (
            [node]
            if node
            else ["nacre-ai-tools", "node"]
            if shutil.which("nacre-ai-tools")
            else None
        )
        if command is None:
            self.skipTest("JavaScript runtime unavailable")
        source = (
            (ROOT.parent / "login/LogoData.js")
            .read_text()
            .replace(".pragma library", "")
        )
        colors = dict(
            primary="fefaf1",
            secondary="918178",
            tertiary="404077",
            primaryFixed="fffafa",
            surface="fff3df",
            frame="fff3df",
            onSurface="171310",
        )
        args = [
            "#" + colors[k]
            for k in (
                "primary",
                "secondary",
                "tertiary",
                "primaryFixed",
                "frame",
                "onSurface",
            )
        ]
        with tempfile.TemporaryDirectory() as folder:
            script = Path(folder) / "binding.js"
            script.write_text(
                source + "\nprocess.stdout.write(colored(..." + json.dumps(args) + "));"
            )
            result = subprocess.check_output([*command, str(script)], text=True)
            self.assertEqual(result, brand.svg(False, colors, "full"))

    def test_app_symbols_sit_under_the_lip_and_leave_the_shell_alone(self):
        templates = brand.templates()
        shells = set()
        for app in brand.APPLICATIONS:
            for variant in ("full", "compact"):
                art = ET.fromstring(templates[f"{app}-{variant}"])
                symbol = [n for n in art if n.get("class") == "symbol"]
                self.assertTrue(symbol, app)
                shells.add(
                    tuple(
                        n.get("d") for n in art if n.get("class") in ("lit", "shaded")
                    )
                )
        self.assertEqual(len(shells), 1)
        colors = dict(primary="ce5483", secondary="7ea4da", frame="12121a")

        def part(source, wanted):
            art = ET.fromstring(source)
            for node in list(art):
                kind = node.get("class")
                if kind and (kind == "symbol") != wanted:
                    art.remove(node)
            image = brand.raster(ET.tostring(art, encoding="unicode"), 320)
            return image.getchannel("A").point(lambda alpha: 255 * (alpha > 127))

        for app in brand.APPLICATIONS:
            for variant in ("full", "compact"):
                source = brand.svg(False, colors, f"{app}-{variant}")
                symbol, shell = part(source, True), part(source, False)
                self.assertIsNone(
                    ImageChops.multiply(symbol, shell).getbbox(), f"{app} {variant}"
                )
                left, top, _, _ = symbol.getbbox()
                self.assertGreater(left, 160, f"{app} {variant}")
                self.assertGreater(top, 120, f"{app} {variant}")
