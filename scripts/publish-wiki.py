#!/usr/bin/env python3
"""Publish docs/wiki to the GitHub wiki of this repository.

docs/wiki is the source; the GitHub wiki is a copy of it. README.md becomes
the wiki's Home page, links between pages lose their `.md`, and links into the
rest of the repository point at github.com. Run it from anywhere:

    scripts/publish-wiki.py [--dry-run]

The wiki must already hold a page (GitHub creates its git repository only
when the first page is made on the web).
"""
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

REPO = "aikawa9376/tsumugi"
BLOB = f"https://github.com/{REPO}/blob/main/docs/"
TREE = f"https://github.com/{REPO}/tree/main/docs/"
ROOT = pathlib.Path(__file__).resolve().parent.parent
SOURCE = ROOT / "docs" / "wiki"


def page(name: str) -> str:
    return "Home" if name == "README" else name


def convert(text: str) -> str:
    def link(match: re.Match) -> str:
        target = match.group(1)
        if target.startswith("../"):
            rest = target[3:]
            return "](" + (TREE if rest.endswith("/") or rest == "" else BLOB) + rest + ")"
        m = re.fullmatch(r"([A-Za-z0-9_-]+)\.md(#.*)?", target)
        if m:
            return "](" + page(m.group(1)) + (m.group(2) or "") + ")"
        return match.group(0)

    return re.sub(r"\]\(([^)\s]+)\)", link, text)


def main() -> int:
    dry = "--dry-run" in sys.argv
    with tempfile.TemporaryDirectory() as tmp:
        wiki = pathlib.Path(tmp) / "wiki"
        subprocess.run(
            ["git", "clone", "--quiet", f"git@github.com:{REPO}.wiki.git", str(wiki)],
            check=True,
        )
        for old in wiki.glob("*.md"):
            old.unlink()
        for src in sorted(SOURCE.glob("*.md")):
            (wiki / (page(src.stem) + ".md")).write_text(convert(src.read_text()))
        for other in SOURCE.iterdir():
            if other.is_file() and other.suffix != ".md":
                shutil.copy(other, wiki / other.name)
        git = ["git", "-C", str(wiki)]
        subprocess.run(git + ["add", "-A"], check=True)
        if subprocess.run(git + ["diff", "--cached", "--quiet"]).returncode == 0:
            print("wiki already up to date")
            return 0
        subprocess.run(git + ["diff", "--cached", "--stat"], check=True)
        if dry:
            return 0
        head = subprocess.run(
            ["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
        subprocess.run(git + ["commit", "--quiet", "-m", f"Sync from docs/wiki at {head}"], check=True)
        subprocess.run(git + ["push", "--quiet", "origin", "HEAD"], check=True)
        print("wiki published")
    return 0


if __name__ == "__main__":
    sys.exit(main())
