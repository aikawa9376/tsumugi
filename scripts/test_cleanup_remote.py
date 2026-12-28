"""Exercise the one-off cleanup only inside a private fixture."""

import contextlib
import io
import os
from pathlib import Path
import socket
import tempfile
import unittest

import cleanup_remote


class Cleanup(unittest.TestCase):
    def test_only_old_empty_directories_and_dead_links_are_removed(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
            root = Path(tmp)
            old, new, instance = [root / (c * 32) for c in "abc"]
            for folder in (old, new, instance):
                folder.mkdir(mode=0o700)
            os.utime(old, (1, 1))
            missing, refused, live, uncertain = [
                instance / (c * 32 + ".sock") for c in "abcd"
            ]
            missing.symlink_to(root / "missing")
            refused.symlink_to(root / "closed")
            with socket.socket(socket.AF_UNIX) as closed:
                closed.bind(str(refused.readlink()))
            dead, recent = [instance / (c * 32 + ".sock") for c in "ef"]
            for path in (dead, recent):
                with socket.socket(socket.AF_UNIX) as closed:
                    closed.bind(str(path))
            os.utime(dead, (1, 1))
            uncertain.symlink_to(root / "file")
            uncertain.readlink().touch()
            live.symlink_to(root / "open")
            with socket.socket(socket.AF_UNIX) as listener:
                listener.bind(str(live.readlink()))
                listener.listen()
                output = io.StringIO()
                with contextlib.redirect_stdout(output):
                    cleanup_remote.clean(root)
                for path in (old, missing, refused, dead):
                    self.assertIn(str(path), output.getvalue())
                    self.assertTrue(os.path.lexists(path))
                with contextlib.redirect_stdout(io.StringIO()):
                    cleanup_remote.clean(root, remove=True)
                for path in (old, missing, refused, dead):
                    self.assertFalse(os.path.lexists(path))
                for path in (new, live, uncertain, recent, root / "closed"):
                    self.assertTrue(path.exists())
