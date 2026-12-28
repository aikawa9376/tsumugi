#!/usr/bin/env python3
"""Preview abandoned remote links, old dead sockets and old empty folders. Review before --remove."""

import argparse
import errno
import os
from pathlib import Path
import re
import socket
import stat
import time


def private(folder):
    info = folder.lstat()
    return (stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid()
            and not info.st_mode & 0o077)


def stale(link):
    try:
        target = link.stat()
    except FileNotFoundError:
        return True
    if not stat.S_ISSOCK(target.st_mode):
        return False
    with socket.socket(socket.AF_UNIX) as probe:
        probe.setblocking(False)
        return probe.connect_ex(str(link)) in (errno.ENOENT, errno.ECONNREFUSED)


def clean(root, remove=False):
    cutoff = time.time() - 86400
    if not private(root):
        raise SystemExit(f"Refusing non-private socket root {root}")
    for folder in sorted(root.iterdir()):
        if not re.fullmatch("[0-9a-f]{32}", folder.name):
            continue
        try:
            if not private(folder):
                continue
            entries = sorted(folder.iterdir())
            if not entries and folder.lstat().st_mtime < cutoff:
                if remove:
                    folder.rmdir()
                print("Removed" if remove else "Would remove", folder)
            for link in entries:
                if not re.fullmatch(r"[0-9a-f]{32}\.sock", link.name):
                    continue
                original = link.lstat()
                # A socket refuses connections between bind and listen too.
                old = stat.S_ISSOCK(original.st_mode) and original.st_mtime < cutoff
                if not (stat.S_ISLNK(original.st_mode) or old) or not stale(link):
                    continue
                if remove:
                    if not os.path.samestat(original, link.lstat()) or not stale(link):
                        continue
                    link.unlink()
                print("Removed" if remove else "Would remove", link)
        except OSError as error:
            print("Skipped", folder, error)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--remove", action="store_true", help="delete the listed candidates")
    args = parser.parse_args()
    clean(Path(f"/tmp/tsumugi-r-{os.geteuid()}"), args.remove)
