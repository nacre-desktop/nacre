"""Repository promotion validates real package metadata, signatures and retention."""

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location(
    "arch_repository", ROOT / "packaging/arch/repository.py"
)
repository = importlib.util.module_from_spec(spec)
spec.loader.exec_module(repository)


def commit_all(root):
    git = ["git", "-C", str(root), "-c", "user.name=t", "-c", "user.email=t@t"]
    subprocess.run(git[:3] + ["init", "-q"], check=True)
    subprocess.run(git + ["add", "-A"], check=True)
    subprocess.run(git + ["commit", "-qm", "x"], check=True)
    return subprocess.check_output(git + ["rev-parse", "HEAD"], text=True).strip()


@unittest.skipUnless(
    all(shutil.which(tool) for tool in ("gpg", "repo-add", "bsdtar", "vercmp")),
    "Arch repository tools unavailable",
)
class RepositoryTests(unittest.TestCase):
    build_info = ""  # Extra lines, to make a rebuilt archive differ.

    def test_bootstrap_and_public_key_have_the_same_pinned_signing_identity(self):
        with tempfile.TemporaryDirectory() as folder:
            listing = subprocess.check_output(
                [
                    "gpg",
                    "--homedir",
                    folder,
                    "--batch",
                    "--with-colons",
                    "--show-keys",
                    str(ROOT / "packaging/keys/nacre-repo.asc"),
                ],
                text=True,
                stderr=subprocess.DEVNULL,
            )
        fingerprint = next(
            line.split(":")[9]
            for line in listing.splitlines()
            if line.startswith("fpr:")
        )
        self.assertEqual(
            fingerprint,
            (ROOT / "packaging/keys/nacre-repo.fingerprint").read_text().strip(),
        )
        self.assertIn(
            "fingerprint=" + fingerprint + "\n",
            (ROOT / "packaging/arch/bootstrap.sh").read_text(),
        )

    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="nacre-repository-proof-")
        self.addCleanup(temporary.cleanup)
        self.base = Path(temporary.name)
        self.root = self.base / "source"
        self.artifacts = self.base / "artifacts"
        (self.root / "packaging/keys").mkdir(parents=True)
        (self.root / "packaging/arch").mkdir()
        (self.root / "packaging/arch/bootstrap.sh").write_text("#!/bin/sh\nexit 0\n")
        self.revision = commit_all(self.root)
        (self.root / "packaging/sessions.json").write_text(
            json.dumps(
                {
                    name: {"package": "nacre-session-" + name}
                    for name in ("lamella", "niri", "hyprland")
                }
            )
        )
        (self.root / "dependencies.lock.json").write_text(
            '{"orient":{"version":"0.1.0-dev.7"}}'
        )
        for name in ("nacre", "orient", "niri", "clasp"):
            (self.artifacts / name).mkdir(parents=True)
        (self.artifacts / "nacre/PKGBUILD").write_text(
            "source=('nacre::git+https://github.com/nacre-desktop/nacre.git#commit="
            + self.revision
            + "')\n"
        )
        (self.artifacts / "nacre/.SRCINFO").write_text("pkgbase = nacre\n")
        (self.artifacts / "installed-runtime.log").write_text(
            "FRESH_USER_PACKAGE_PROOF_OK\n" * 4
        )
        (self.root / "packaging/arch/niri").mkdir()
        shutil.copy2(
            ROOT / "packaging/arch/niri/recipe.py",
            self.root / "packaging/arch/niri/recipe.py",
        )
        fork_spec = importlib.util.spec_from_file_location(
            "fixture_fork", ROOT / "packaging/arch/niri/recipe.py"
        )
        fork = importlib.util.module_from_spec(fork_spec)
        fork_spec.loader.exec_module(fork)
        (self.artifacts / "niri/PKGBUILD").write_text(
            f"_commit={fork.SOURCE}\n# fixture\n"
        )
        (self.root / "packaging/arch/clasp").mkdir()
        shutil.copy2(
            ROOT / "packaging/arch/clasp/recipe.py",
            self.root / "packaging/arch/clasp/recipe.py",
        )
        clasp_spec = importlib.util.spec_from_file_location(
            "fixture_clasp", ROOT / "packaging/arch/clasp/recipe.py"
        )
        clasp = importlib.util.module_from_spec(clasp_spec)
        clasp_spec.loader.exec_module(clasp)
        (self.artifacts / "clasp/PKGBUILD").write_text(
            f"CLASP_COMMIT={clasp.SOURCE}\n# fixture\n"
        )
        self.recipe_digest = hashlib.sha256(
            (self.artifacts / "nacre/PKGBUILD").read_bytes()
        ).hexdigest()
        self.make_packages(1)

    def archive(self, name, version, dependencies=()):
        with tempfile.TemporaryDirectory(dir=self.base) as temporary:
            folder = Path(temporary)
            info = [
                f"pkgname = {name}",
                f"pkgver = {version}",
                "arch = x86_64",
                "pkgdesc = Test fixture",
                "builddate = 1",
                "packager = Fixture",
                "size = 0",
                "license = MIT",
                *("depend = " + dep for dep in dependencies),
            ]
            (folder / ".PKGINFO").write_text("\n".join(info) + "\n")
            (folder / ".BUILDINFO").write_text(
                "pkgbuild_sha256sum = "
                + (
                    hashlib.sha256(
                        (
                            self.artifacts
                            / ("clasp" if name == "clasp" else "niri")
                            / "PKGBUILD"
                        ).read_bytes()
                    ).hexdigest()
                    if name in ("lamella", "clasp")
                    else self.recipe_digest
                )
                + "\n"
                + self.build_info
            )
            path = (
                self.artifacts
                / (
                    "orient"
                    if name == "orient"
                    else "clasp"
                    if name == "clasp"
                    else "niri"
                    if name == "lamella"
                    else "nacre"
                )
                / f"{name}-{version}-x86_64.pkg.tar.zst"
            )
            subprocess.run(
                [
                    "bsdtar",
                    "--zstd",
                    "-cf",
                    str(path),
                    "-C",
                    str(folder),
                    ".PKGINFO",
                    ".BUILDINFO",
                ],
                check=True,
            )
            return path

    def make_packages(self, sequence, version=None):
        for path in (self.artifacts / "nacre").glob("*.pkg.tar.zst"):
            path.unlink()
        version = version or f"0.1.0dev2.r{sequence}.gaaaaaaaaaaaa"
        self.archive("nacre", version + "-1", ("orient=0.1.0dev7", "nacre-keyring"))
        self.archive("nacre-keyring", version + "-1")
        for name in (
            "nacre-ai",
            "nacre-brain",
            "nacre-session-lamella",
            "nacre-session-niri",
            "nacre-session-hyprland",
        ):
            self.archive(name, version + "-1", ("nacre=" + version,))
        if not list((self.artifacts / "niri").glob("*.pkg.tar.zst")):
            self.archive("lamella", "26.04.r3079.g1028c5b9-1", ("niri>=26.04",))
        if not list((self.artifacts / "orient").glob("*.pkg.tar.zst")):
            self.archive("orient", "0.1.0dev7-1")
        if not list((self.artifacts / "clasp").glob("*.pkg.tar.zst")):
            self.archive("clasp", "0.1.0.r1.gaaaaaaaa-1", ("pam",))

    def test_missing_runtime_proof_and_wrong_recipe_are_rejected(self):
        proof = self.artifacts / "installed-runtime.log"
        proof.write_text("FRESH_USER_PACKAGE_PROOF_OK\n")
        with self.assertRaisesRegex(ValueError, "all four"):
            repository.verify_artifacts(self.root, self.artifacts)
        proof.write_text("FRESH_USER_PACKAGE_PROOF_OK\n" * 4)
        (self.artifacts / "nacre/PKGBUILD").write_text(
            (self.artifacts / "nacre/PKGBUILD").read_text() + "# changed recipe\n"
        )
        with self.assertRaisesRegex(ValueError, "tested recipe"):
            repository.verify_artifacts(self.root, self.artifacts)

    def test_orient_stays_separate_and_its_tested_version_is_required(self):
        paths, records, source = repository.verify_artifacts(self.root, self.artifacts)
        self.assertEqual(source, self.revision)
        self.assertIn("orient", paths)
        self.assertIn("orient=0.1.0dev7", records["nacre"]["dependencies"])
        (self.root / "dependencies.lock.json").write_text(
            '{"orient":{"version":"0.1.0-dev.8"}}'
        )
        with self.assertRaisesRegex(ValueError, "separately tested Orient"):
            repository.verify_artifacts(self.root, self.artifacts)

    def test_core_requires_the_keyring_of_its_own_cut(self):
        _, records, _ = repository.verify_artifacts(self.root, self.artifacts)
        self.assertIn("nacre-keyring", records)
        self.archive("nacre-keyring", "0.1.0dev2.r0.gaaaaaaaaaaaa-1")
        (
            self.artifacts
            / "nacre/nacre-keyring-0.1.0dev2.r1.gaaaaaaaaaaaa-1-x86_64.pkg.tar.zst"
        ).unlink()
        with self.assertRaisesRegex(ValueError, "nacre-keyring of its own cut"):
            repository.verify_artifacts(self.root, self.artifacts)
        self.make_packages(1)
        self.archive("nacre", "0.1.0dev2.r1.gaaaaaaaaaaaa-1", ("orient=0.1.0dev7",))
        with self.assertRaisesRegex(ValueError, "nacre-keyring of its own cut"):
            repository.verify_artifacts(self.root, self.artifacts)

    def test_publication_refuses_a_signing_subkey_near_its_published_expiry(self):
        gnupg = self.base / "expiry-gnupg"
        gnupg.mkdir(mode=0o700)
        key = self.root / "packaging/keys/nacre-repo.asc"

        def gpg(*args):
            return repository.run(
                "gpg",
                "--batch",
                "--pinentry-mode",
                "loopback",
                "--passphrase",
                "",
                *args,
            )

        with patch.dict(os.environ, {"GNUPGHOME": str(gnupg)}):
            try:
                # Same shape as the real key: certify-only primary, signing subkey.
                gpg(
                    "--quick-generate-key",
                    "Expiry fixture <fixture@example.invalid>",
                    "ed25519",
                    "cert",
                    "2y",
                )
                listing = gpg("--with-colons", "--list-keys")
                primary = next(
                    line.split(":")[9]
                    for line in listing.splitlines()
                    if line.startswith("fpr:")
                )
                gpg("--quick-add-key", primary, "ed25519", "sign", "30d")
                listing = gpg(
                    "--with-colons", "--with-subkey-fingerprint", "-k", primary
                )
                subkey = [
                    line.split(":")[9]
                    for line in listing.splitlines()
                    if line.startswith("fpr:")
                ][-1]
                key.write_text(gpg("--armor", "--export", primary))
                with self.assertRaisesRegex(ValueError, subkey + " is valid .*90 days"):
                    repository.check_signing_expiry(self.root, primary)
                # Renewing only the signing keyring is not enough: users verify
                # with the published key, so the shipped copy must be renewed too.
                gpg("--quick-set-expire", primary, "1y", subkey)
                with self.assertRaisesRegex(ValueError, "90 days"):
                    repository.check_signing_expiry(self.root, primary)
                key.write_text(gpg("--armor", "--export", primary))
                repository.check_signing_expiry(self.root, primary)
                gpg("--quick-set-expire", primary, "30d")
                key.write_text(gpg("--armor", "--export", primary))
                with self.assertRaisesRegex(ValueError, "90 days"):
                    repository.check_signing_expiry(self.root, primary)
                key.write_text((ROOT / "packaging/keys/nacre-repo.asc").read_text())
                with self.assertRaisesRegex(ValueError, "is not in packaging"):
                    repository.check_signing_expiry(self.root, primary)
            finally:
                subprocess.run(["gpgconf", "--kill", "gpg-agent"], capture_output=True)

    def test_bootstrap_renders_from_the_tested_revision(self):
        script = self.root / "packaging/arch/bootstrap.sh"
        script.write_text("frontend=@NACRE_PACMAN_FRONTEND@\n")
        (self.root / "tools").mkdir()
        (self.root / "tools/package_transaction.py").write_text("old = 1\n")
        tested = commit_all(self.root)
        script.write_text("changed\n")
        (self.root / "tools/package_transaction.py").write_text("new = 1\n")
        self.assertEqual(
            repository.render_bootstrap(self.root, tested),
            "frontend='old = 1\n\nmain()\n'\n",
        )
        # A checkout owned by another user, as in the publishing container.
        with patch.dict(os.environ, {"GIT_TEST_ASSUME_DIFFERENT_OWNER": "1"}):
            self.assertIn("old = 1", repository.render_bootstrap(self.root, tested))
        self.assertEqual(repository.render_bootstrap(self.root), "changed\n")

    def test_fork_recipe_must_keep_the_reviewed_pin(self):
        (self.artifacts / "niri/PKGBUILD").write_text("_commit=" + "b" * 40 + "\n")
        with self.assertRaisesRegex(ValueError, "reviewed source"):
            repository.verify_artifacts(self.root, self.artifacts)

    def test_clasp_recipe_must_keep_the_reviewed_pin(self):
        (self.artifacts / "clasp/PKGBUILD").write_text(
            "CLASP_COMMIT=" + "b" * 40 + "\n"
        )
        with self.assertRaisesRegex(ValueError, "Clasp recipe must pin"):
            repository.verify_artifacts(self.root, self.artifacts)

    def test_signed_repository_retains_previous_cut_and_refuses_tampering(self):
        gnupg = self.base / "gnupg"
        gnupg.mkdir(mode=0o700)
        with patch.dict(os.environ, {"GNUPGHOME": str(gnupg)}):
            try:
                subprocess.run(
                    [
                        "gpg",
                        "--batch",
                        "--pinentry-mode",
                        "loopback",
                        "--passphrase",
                        "",
                        "--quick-generate-key",
                        "Repository fixture <fixture@example.invalid>",
                        "ed25519",
                        "sign",
                        "1d",
                    ],
                    check=True,
                    capture_output=True,
                )
                listing = repository.run(
                    "gpg", "--batch", "--with-colons", "--list-secret-keys"
                )
                fingerprint = next(
                    line.split(":")[9]
                    for line in listing.splitlines()
                    if line.startswith("fpr:")
                )
                (self.root / "packaging/keys/nacre-repo.asc").write_text(
                    repository.run("gpg", "--batch", "--armor", "--export", fingerprint)
                )
                first = self.base / "first"
                record = repository.build(
                    self.root, self.artifacts, first, fingerprint, self.revision, "123"
                )
                previous = first / "arch/dev/x86_64"
                self.assertFalse(any(path.is_symlink() for path in first.rglob("*")))
                self.assertEqual(
                    (previous / "SRCINFO").read_bytes(),
                    (self.artifacts / "nacre/.SRCINFO").read_bytes(),
                )
                self.assertFalse((previous / ".SRCINFO").exists())
                subprocess.run(
                    ["sha256sum", "--check", "PACKAGE-SHA256SUMS"],
                    cwd=previous,
                    check=True,
                    capture_output=True,
                )
                repository.run(
                    "gpg",
                    "--verify",
                    str(previous / "nacre-dev.db.sig"),
                    str(previous / "nacre-dev.db"),
                )
                self.make_packages(2)
                second = self.base / "second"
                repository.build(
                    self.root,
                    self.artifacts,
                    second,
                    fingerprint,
                    self.revision,
                    "124",
                    previous,
                )
                old_archive = previous / record["packages"]["nacre"]["filename"]
                self.assertTrue(
                    (second / "arch/dev/x86_64" / old_archive.name).is_file()
                )
                self.assertIn(
                    "<title>Nacre development packages</title>",
                    (second / "index.html").read_text(),
                )
                # The next publication must accept every family build() retains.
                served = second / "arch/dev/x86_64"
                (self.root / "packaging/keys/nacre-repo.fingerprint").write_text(
                    fingerprint + "\n"
                )
                # Packages published under a name from before a rename stay behind.
                manifest = served / "release.json"
                public = json.loads(manifest.read_text())
                public["retained"]["nacre-niri"] = [
                    {"filename": "nacre-niri-26.04-1-x86_64.pkg.tar.zst", "sha256": ""}
                ]
                manifest.write_text(json.dumps(public))
                Path(str(manifest) + ".sig").unlink()
                repository.sign(manifest, fingerprint)
                with (
                    patch.object(repository, "ROOT", self.root),
                    patch.object(
                        repository,
                        "urlopen",
                        lambda request, timeout: (
                            served / request.full_url.rsplit("/", 1)[1]
                        ).open("rb"),
                    ),
                ):
                    self.assertTrue(repository.fetch_previous(self.base / "fetched"))
                # The same recipe built again under its version: the published bytes stay.
                fork = record["packages"]["lamella"]
                rebuilt = self.artifacts / "niri" / fork["filename"]
                original = rebuilt.read_bytes()

                def rebuild(dependency, build_info=""):
                    self.build_info = build_info
                    path = self.archive("lamella", fork["version"], (dependency,))
                    self.assertNotEqual(repository.digest(path), fork["sha256"])

                def publish(folder):
                    return repository.build(
                        self.root,
                        self.artifacts,
                        self.base / folder,
                        fingerprint,
                        self.revision,
                        "127",
                        previous,
                    )

                self.make_packages(4)
                rebuild("niri>=26.04", "builddate = 2\n")
                kept = publish("kept")
                self.assertEqual(kept["packages"]["lamella"], fork)
                self.assertEqual(kept["retained"]["lamella"], [fork])
                self.assertEqual(
                    (
                        self.base / "kept/arch/dev/x86_64" / fork["filename"]
                    ).read_bytes(),
                    original,
                )
                rebuild("niri>=27")
                with self.assertRaisesRegex(ValueError, "was rebuilt: lamella"):
                    publish("other-dependencies")
                recipe = self.artifacts / "niri/PKGBUILD"
                tested = recipe.read_text()
                recipe.write_text(tested + "# changed\n")
                rebuild("niri>=26.04")
                with self.assertRaisesRegex(ValueError, "was rebuilt: lamella"):
                    publish("other-recipe")
                recipe.write_text(tested)
                rebuilt.write_bytes(original)
                # Nacre's own version names its commit; it is never built twice.
                self.build_info = "builddate = 2\n"
                self.make_packages(1)
                with self.assertRaisesRegex(ValueError, "was rebuilt: nacre$"):
                    publish("own-package")
                self.build_info = ""
                self.make_packages(3, "0.1.0")
                repository.build(
                    self.root,
                    self.artifacts,
                    self.base / "public",
                    fingerprint,
                    self.revision,
                    "126",
                )
                self.assertIn(
                    "<title>Nacre packages</title><h1>Nacre packages</h1>",
                    (self.base / "public/index.html").read_text(),
                )
                self.make_packages(3)
                old_archive.write_bytes(old_archive.read_bytes() + b"tampered")
                with self.assertRaisesRegex(ValueError, "checksum changed"):
                    repository.build(
                        self.root,
                        self.artifacts,
                        self.base / "bad",
                        fingerprint,
                        self.revision,
                        "125",
                        previous,
                    )
            finally:
                subprocess.run(["gpgconf", "--kill", "gpg-agent"], capture_output=True)
