import importlib.util
import os
from pathlib import Path
import stat
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock


MODULE = Path(__file__).parents[1] / "writer_lease.py"
SPEC = importlib.util.spec_from_file_location("writer_lease", MODULE)
writer_lease = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(writer_lease)


class WriterLeaseTests(unittest.TestCase):
    def test_readlink_returns_the_target_without_following_it(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                target = root / "target-file"
                target.write_text("link target contents")
                (root / "socket-link").symlink_to(target.name)
                self.assertEqual(lease.readlink("socket-link"), target.name)
                self.assertIsNone(lease.readlink("missing-link"))

    def test_readlink_rejects_replacement_during_read(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                link = root / "socket-link"
                link.symlink_to("first-target")
                original_readlink = os.readlink
                root_fd = lease._dirs[-1]

                def replace_then_read(name, *, dir_fd=None):
                    self.assertEqual(name, "")
                    os.unlink("socket-link", dir_fd=root_fd)
                    os.symlink("replacement-target", "socket-link", dir_fd=root_fd)
                    pinned = os.fstat(dir_fd)
                    replacement = os.stat(
                        "socket-link", dir_fd=root_fd, follow_symlinks=False
                    )
                    self.assertNotEqual(
                        (pinned.st_dev, pinned.st_ino),
                        (replacement.st_dev, replacement.st_ino),
                    )
                    target = original_readlink(name, dir_fd=dir_fd)
                    self.assertEqual(target, "first-target")
                    return target

                with mock.patch.object(
                    writer_lease.os, "readlink", side_effect=replace_then_read
                ):
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        lease.readlink("socket-link")
                self.assertEqual(os.readlink(link), "replacement-target")

    def test_readlink_rejects_metadata_change_during_pinned_read(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                link = root / "socket-link"
                link.symlink_to("target")
                original_readlink = os.readlink
                root_fd = lease._dirs[-1]

                def touch_then_read(name, *, dir_fd=None):
                    self.assertEqual(name, "")
                    current = os.stat(
                        "socket-link", dir_fd=root_fd, follow_symlinks=False
                    )
                    os.utime(
                        "socket-link",
                        ns=(current.st_atime_ns, current.st_mtime_ns + 1_000_000_000),
                        dir_fd=root_fd,
                        follow_symlinks=False,
                    )
                    target = original_readlink(name, dir_fd=dir_fd)
                    self.assertEqual(target, "target")
                    return target

                with mock.patch.object(
                    writer_lease.os, "readlink", side_effect=touch_then_read
                ):
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        lease.readlink("socket-link")

    def test_readlink_closes_pinned_symlink_after_success_and_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                link = root / "socket-link"
                link.symlink_to("target")
                before = set(os.listdir("/proc/self/fd"))
                self.assertEqual(lease.readlink("socket-link"), "target")
                self.assertEqual(set(os.listdir("/proc/self/fd")), before)

                def fail_read(*args, **kwargs):
                    raise OSError("injected pinned read failure")

                with mock.patch.object(
                    writer_lease.os, "readlink", side_effect=fail_read
                ):
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        lease.readlink("socket-link")
                self.assertEqual(set(os.listdir("/proc/self/fd")), before)

    def test_readlink_rejects_foreign_owner_or_unsafe_link_mode(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                (root / "socket-link").symlink_to("target")
                original_stat = os.stat
                root_fd = lease._dirs[-1]

                for overrides in (
                    {"st_uid": os.getuid() + 1},
                    {"st_mode": stat.S_IFLNK | 0o755},
                ):
                    with self.subTest(overrides=overrides):

                        def unsafe_link_stat(name, *args, expected=overrides, **kwargs):
                            meta = original_stat(name, *args, **kwargs)
                            if (
                                name == "socket-link"
                                and kwargs.get("dir_fd") == root_fd
                            ):
                                values = {
                                    "st_dev": meta.st_dev,
                                    "st_ino": meta.st_ino,
                                    "st_uid": meta.st_uid,
                                    "st_mode": meta.st_mode,
                                    "st_ctime_ns": meta.st_ctime_ns,
                                    "st_mtime_ns": meta.st_mtime_ns,
                                    "st_size": meta.st_size,
                                    "st_nlink": meta.st_nlink,
                                }
                                values.update(expected)
                                return SimpleNamespace(**values)
                            return meta

                        with mock.patch.object(
                            writer_lease.os, "stat", side_effect=unsafe_link_stat
                        ):
                            with self.assertRaises(writer_lease.WriterLeaseError):
                                lease.readlink("socket-link")

    def test_readlink_missing_result_requires_stable_absence(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                original_stat = os.stat
                inserted = False
                root_fd = lease._dirs[-1]

                def insert_after_missing(name, *args, **kwargs):
                    nonlocal inserted
                    try:
                        return original_stat(name, *args, **kwargs)
                    except FileNotFoundError:
                        if (
                            name == "appearing-link"
                            and kwargs.get("dir_fd") == root_fd
                            and not inserted
                        ):
                            inserted = True
                            os.symlink("target", name, dir_fd=root_fd)
                        raise

                with mock.patch.object(
                    writer_lease.os, "stat", side_effect=insert_after_missing
                ):
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        lease.readlink("appearing-link")

    def test_readlink_rejects_nonlink_and_invalid_basename(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                (root / "regular-file").write_text("not a link")
                with self.assertRaises(writer_lease.WriterLeaseError):
                    lease.readlink("regular-file")
                for name in (
                    "nested/link",
                    "..",
                    ".",
                    "",
                    b"socket-link",
                    "bad\0name",
                ):
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        lease.readlink(name)

    def test_readlink_fails_closed_without_path_fd_support(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                (root / "socket-link").symlink_to("target")
                with mock.patch.object(writer_lease.os, "O_PATH", None):
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        lease.readlink("socket-link")

    def test_readlink_rejects_unsafe_parent_and_replaced_ancestry(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            parent = base / "parent"
            parent.mkdir(mode=0o700)
            root = parent / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                (root / "socket-link").symlink_to("target")
                parent.chmod(0o770)
                with self.assertRaises(writer_lease.WriterLeaseError):
                    lease.readlink("socket-link")

        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            parent = base / "parent"
            parent.mkdir(mode=0o700)
            config = parent / "config"
            root = config / "nacre"
            with writer_lease.writer_lease(root) as lease:
                (root / "socket-link").symlink_to("target")
                original_readlink = os.readlink

                def replace_ancestor_then_read(name, *, dir_fd=None):
                    retired = base / "retired-config"
                    config.rename(retired)
                    config.mkdir(mode=0o700)
                    (config / "nacre").mkdir(mode=0o700)
                    return original_readlink(name, dir_fd=dir_fd)

                with mock.patch.object(
                    writer_lease.os,
                    "readlink",
                    side_effect=replace_ancestor_then_read,
                ):
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        lease.readlink("socket-link")
                self.assertFalse((config / "nacre" / "socket-link").exists())

    def test_lease_publishes_and_excludes_another_writer(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "private" / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                lease.publish("profile.lua", b"managed\n")
                self.assertEqual((root / "profile.lua").read_bytes(), b"managed\n")
                with self.assertRaises(writer_lease.WriterLeaseError):
                    with writer_lease.writer_lease(root):
                        self.fail("second writer acquired a held destination")

    def test_inherited_fd_must_be_the_lock_owner(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                duplicate = os.dup(lease.fd)
                with writer_lease.writer_lease(root, inherited_fd=duplicate):
                    pass
                with self.assertRaises(writer_lease.WriterLeaseError):
                    with writer_lease.writer_lease(root):
                        self.fail(
                            "closing inherited duplicate released the parent's lock"
                        )

                unlocked = os.open(root / ".writer.lock", os.O_RDWR | os.O_CLOEXEC)
                try:
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        with writer_lease.writer_lease(root, inherited_fd=unlocked):
                            self.fail("unlocked descriptor was accepted")
                finally:
                    os.close(unlocked)

    def test_inherited_fd_cannot_borrow_an_unrelated_holders_lock(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "config" / "nacre"
            with writer_lease.writer_lease(root):
                unrelated = os.open(root / ".writer.lock", os.O_RDWR | os.O_CLOEXEC)
                try:
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        with writer_lease.writer_lease(root, inherited_fd=unrelated):
                            self.fail("descriptor without the lock was accepted")
                finally:
                    os.close(unrelated)

    def test_inherited_fd_must_match_the_requested_destination(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            first = base / "first" / "nacre"
            second = base / "second" / "nacre"
            with writer_lease.writer_lease(second):
                pass
            second_lock = second / ".writer.lock"
            before = (second_lock.stat().st_ino, second_lock.read_bytes())
            with writer_lease.writer_lease(first) as lease:
                duplicate = os.dup(lease.fd)
                try:
                    with self.assertRaises(writer_lease.WriterLeaseError):
                        with writer_lease.writer_lease(second, inherited_fd=duplicate):
                            self.fail("a lock fd for another destination was accepted")
                finally:
                    os.close(duplicate)
            self.assertEqual(
                (second_lock.stat().st_ino, second_lock.read_bytes()), before
            )
            self.assertFalse((second / "profile.lua").exists())

    def test_symlinked_ancestor_resolves_once_and_a_later_swap_is_refused(self):
        # /home on another disk, or ~/.config stowed into a dotfiles repo.
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            home = base / "home"
            home.mkdir(mode=0o700)
            dotfiles = base / "dotfiles"
            dotfiles.mkdir(mode=0o700)
            (home / ".config").symlink_to(dotfiles, target_is_directory=True)
            root = home / ".config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                self.assertEqual(lease.root, root)
                lease.publish("profile.lua", b"managed\n")
                self.assertEqual(
                    (dotfiles / "nacre" / "profile.lua").read_bytes(), b"managed\n"
                )
                with self.assertRaises(writer_lease.WriterLeaseError):
                    with writer_lease.writer_lease(dotfiles / "nacre"):
                        self.fail("the real path bypassed the held lease")
                elsewhere = base / "elsewhere"
                (elsewhere / "nacre").mkdir(mode=0o700, parents=True)
                (home / ".config").unlink()
                (home / ".config").symlink_to(elsewhere, target_is_directory=True)
                with self.assertRaises(writer_lease.WriterLeaseError):
                    lease.publish("profile.lua", b"must not redirect")
                self.assertFalse((elsewhere / "nacre" / "profile.lua").exists())

    def test_refusal_names_the_unsafe_component_and_why(self):
        with tempfile.TemporaryDirectory() as directory:
            shared = Path(directory) / "shared"
            shared.mkdir()
            shared.chmod(0o775)
            with self.assertRaises(writer_lease.WriterLeaseError) as refused:
                with writer_lease.writer_lease(shared / "nacre"):
                    self.fail("a group-writable ancestor was accepted")
            self.assertEqual(
                str(refused.exception),
                f"Nacre destination busy or unsafe: {shared}: writable by group or others",
            )
            self.assertFalse((shared / "nacre").exists())

    def test_unsafe_symlink_target_refusal_leaves_foreign_tree_unchanged(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            parent = base / "parent"
            parent.mkdir(mode=0o700)
            foreign = base / "foreign"
            foreign.mkdir()
            foreign.chmod(0o770)
            sentinel = foreign / "sentinel"
            sentinel.write_bytes(b"foreign")
            identity = sentinel.stat().st_ino
            (parent / "config").symlink_to(foreign, target_is_directory=True)
            with self.assertRaises(writer_lease.WriterLeaseError):
                with writer_lease.writer_lease(parent / "config" / "nacre"):
                    self.fail("a symlink ancestor was accepted")
            self.assertEqual(sentinel.read_bytes(), b"foreign")
            self.assertEqual(sentinel.stat().st_ino, identity)
            self.assertFalse((foreign / "nacre").exists())

    def test_replaced_destination_path_refusal_does_not_touch_replacement(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            parent = base / "parent"
            parent.mkdir(mode=0o700)
            root = parent / "nacre"
            with writer_lease.writer_lease(root) as lease:
                retired = base / "retired"
                root.rename(retired)
                root.mkdir(mode=0o700)
                sentinel = root / "sentinel"
                sentinel.write_bytes(b"replacement")
                identity = sentinel.stat().st_ino
                with self.assertRaises(writer_lease.WriterLeaseError):
                    lease.publish("profile.lua", b"must not reach replacement")
                self.assertEqual(sentinel.read_bytes(), b"replacement")
                self.assertEqual(sentinel.stat().st_ino, identity)
                self.assertFalse((root / "profile.lua").exists())
                self.assertFalse((retired / "profile.lua").exists())

    def test_ancestry_replacement_never_redirects_publication(self):
        with tempfile.TemporaryDirectory() as directory:
            parent = Path(directory) / "parent"
            parent.mkdir(mode=0o700)
            root = parent / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                replacement = Path(directory) / "replacement"
                replacement.mkdir(mode=0o700)
                (parent / "config").rename(replacement / "config")
                (parent / "config").mkdir(mode=0o700)
                with self.assertRaises(writer_lease.WriterLeaseError):
                    lease.publish("profile.lua", b"must not redirect")
                self.assertFalse((parent / "config" / "nacre" / "profile.lua").exists())

    def test_changed_ancestry_mode_is_rejected_before_publication(self):
        with tempfile.TemporaryDirectory() as directory:
            parent = Path(directory) / "parent"
            parent.mkdir(mode=0o700)
            root = parent / "config" / "nacre"
            with writer_lease.writer_lease(root) as lease:
                parent.chmod(0o770)
                with self.assertRaises(writer_lease.WriterLeaseError):
                    lease.publish("profile.lua", b"must not write")
                self.assertFalse((root / "profile.lua").exists())


if __name__ == "__main__":
    unittest.main()
