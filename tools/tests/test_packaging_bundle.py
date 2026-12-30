"""Private staging proof for the imported native UI shell bundle."""

import importlib.util
from pathlib import Path
import tempfile
import unittest


STAGE_PATH = Path(__file__).resolve().parents[2] / "packaging/arch/stage.py"
SPEC = importlib.util.spec_from_file_location("nacre_stage", STAGE_PATH)
stage_module = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(stage_module)


class DefaultSeedTests(unittest.TestCase):
    def test_a_build_folder_under_the_cache_keeps_the_palette_seeds(self):
        with tempfile.TemporaryDirectory() as temp:
            defaults = Path(temp) / ".cache/paru/clone/nacre/defaults"
            for name in (
                ".config/kdeglobals",
                ".cache/nacre/lock-ready/media.txt",
                ".cache/nacre/thumbnail.png",
            ):
                (defaults / name).parent.mkdir(parents=True, exist_ok=True)
                (defaults / name).write_text("seed")
            self.assertEqual(
                {str(p) for p in stage_module.default_seeds(defaults)},
                {".config/kdeglobals", ".cache/nacre/lock-ready/media.txt"},
            )


class UiShellBundleTests(unittest.TestCase):
    def test_private_bundle_and_notices_keep_the_installer_layout(self):
        with tempfile.TemporaryDirectory(prefix="nacre-package-bundle-") as temp:
            root = Path(temp)
            bundle = root / "artifacts/ui-shell"
            binaries = bundle / "bin"
            binaries.mkdir(parents=True)
            for name in (
                "nacre-shell",
                "bead-wallpaper-video",
                "nacre-wallpaper-decode",
            ):
                executable = binaries / name
                executable.write_text("fixture: " + name + "\n")
                executable.chmod(0o755)
            (bundle / "shell/bar").mkdir(parents=True)
            (bundle / "shell/palette.json").write_text("{}\n")
            (bundle / "shell/bar/main.luau").write_text("return {}\n")
            (bundle / "shell").chmod(0o775)
            (bundle / "shell/bar").chmod(0o775)
            (bundle / "shell/palette.json").chmod(0o664)
            (bundle / "shell/bar/main.luau").chmod(0o775)
            product = root / "source"
            product.mkdir(parents=True)
            for name, relative in (
                ("LICENSE-MIT", "packaging/licenses/LICENSE-Bead-MIT"),
                ("LICENSE-GPL-3.0", "LICENSE"),
            ):
                notice = product / relative
                notice.parent.mkdir(parents=True, exist_ok=True)
                notice.write_text("notice: " + name + "\n")
            font_notice = product / "Commissioner-OFL.txt"
            font_notice.write_text("notice: Commissioner-OFL.txt\n")
            dest = root / "pkg"

            stage_module.stage_ui_shell(
                bundle, dest / "usr/lib/nacre/ui-shell", product, font_notice
            )

            private = dest / "usr/lib/nacre/ui-shell"
            for name in (
                "nacre-shell",
                "bead-wallpaper-video",
                "nacre-wallpaper-decode",
            ):
                path = private / "bin" / name
                self.assertEqual(path.read_text(), "fixture: " + name + "\n")
                self.assertTrue(path.stat().st_mode & 0o111)
            self.assertEqual(
                (private / "shell/bar/main.luau").read_text(), "return {}\n"
            )
            self.assertEqual((private / "shell/palette.json").read_text(), "{}\n")
            self.assertEqual((private / "shell").stat().st_mode & 0o777, 0o755)
            self.assertEqual((private / "shell/bar").stat().st_mode & 0o777, 0o755)
            self.assertEqual(
                (private / "shell/palette.json").stat().st_mode & 0o777, 0o644
            )
            self.assertEqual(
                (private / "shell/bar/main.luau").stat().st_mode & 0o777, 0o755
            )
            self.assertEqual((bundle / "shell").stat().st_mode & 0o777, 0o775)
            self.assertEqual((bundle / "shell/bar").stat().st_mode & 0o777, 0o775)
            self.assertEqual(
                (bundle / "shell/palette.json").stat().st_mode & 0o777, 0o664
            )
            self.assertEqual(
                (bundle / "shell/bar/main.luau").stat().st_mode & 0o777, 0o775
            )
            self.assertFalse((dest / "usr/bin/nacre-shell").exists())
            for name in ("LICENSE-MIT", "LICENSE-GPL-3.0", "Commissioner-OFL.txt"):
                self.assertEqual(
                    (dest / "usr/share/licenses/nacre/ui-shell" / name).read_text(),
                    "notice: " + name + "\n",
                )


if __name__ == "__main__":
    unittest.main()
