#!/usr/bin/env python3
"""Checks that a package from mkipk.py is one the TV's installer takes, on webOS 5 too.

usage: python3 scripts/test_mkipk.py
"""
import io
import subprocess
import sys
import tarfile
import tempfile
import unittest
from datetime import datetime, timezone
from pathlib import Path

MKIPK = Path(__file__).resolve().with_name("mkipk.py")


def build():
    with tempfile.TemporaryDirectory() as work:
        program = Path(work) / "gfn-app"
        program.write_bytes(b"program")
        subprocess.run([sys.executable, str(MKIPK), str(program), work], check=True, stdout=subprocess.DEVNULL)
        (package,) = Path(work).glob("*.ipk")
        return package.read_bytes()


def members(package):
    """Each member of the `ar` container: name, time, mode and contents."""
    assert package[:8] == b"!<arch>\n"
    at = 8
    while at < len(package):
        header, size = package[at : at + 60].decode(), int(package[at + 48 : at + 58])
        yield header[:16].rstrip(), int(header[16:28]), header[40:48].rstrip(), package[at + 60 : at + 60 + size]
        at += 60 + size + size % 2


class Package(unittest.TestCase):
    def setUp(self):
        self.members = list(members(build()))

    def test_container_is_the_one_opkg_reads(self):
        self.assertEqual([name for name, *_ in self.members], ["debian-binary", "control.tar.gz", "data.tar.gz"])
        self.assertEqual({mode for _, _, mode, _ in self.members}, {"100644"})

    def test_times_give_tar_nothing_to_warn_about(self):
        times = [time for _, time, _, _ in self.members]
        for _, _, _, body in self.members[1:]:
            times += [entry.mtime for entry in tarfile.open(fileobj=io.BytesIO(body))]
        self.assertGreater(min(times), 0)
        self.assertLess(max(times), datetime(2018, 1, 1, tzinfo=timezone.utc).timestamp())

    def test_same_inputs_give_the_same_bytes(self):
        self.assertEqual(build(), build())


if __name__ == "__main__":
    unittest.main()
