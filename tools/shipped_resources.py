"""Lists every version of every bundled server resource file that git history
has, and the files as they are now: `apps/sixm-server/shipped-resources.txt`, one `<path> <sha256>` a line.

A server updating its bundled resources replaces a file only if it is a
version some build shipped (or the one it recorded writing): this list lets a
server set up before that record existed be updated too. Hashes are of the
text with CRLF line ends made LF, as the server hashes them.

    python tools/shipped_resources.py [<revision>]   # default HEAD
"""

import hashlib
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FOLDER = "apps/sixm-server/resources/"
OUT = ROOT / "apps/sixm-server/shipped-resources.txt"


def git(*args, binary=False):
    out = subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True).stdout
    return out if binary else out.decode()


def main():
    revision = sys.argv[1] if len(sys.argv) > 1 else "HEAD"
    seen = set()
    blobs = {}
    for commit in git("rev-list", revision, "--", FOLDER).split():
        for line in git("ls-tree", "-r", commit, "--", FOLDER).splitlines():
            meta, path = line.split("\t", 1)
            _, kind, blob = meta.split()
            if kind == "blob":
                blobs.setdefault(blob, set()).add(path[len(FOLDER):])
    for blob, paths in blobs.items():
        text = git("cat-file", "blob", blob, binary=True).replace(b"\r\n", b"\n")
        digest = hashlib.sha256(text).hexdigest()
        seen.update((path, digest) for path in paths)
    # And the files as they are now, before they are committed.
    folder = ROOT / FOLDER
    for file in folder.rglob("*"):
        if file.is_file():
            text = file.read_bytes().replace(b"\r\n", b"\n")
            seen.add((file.relative_to(folder).as_posix(), hashlib.sha256(text).hexdigest()))
    lines = [f"{path} {digest}" for path, digest in sorted(seen)]
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(lines)} versions of {len({p for p, _ in seen})} files in {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
