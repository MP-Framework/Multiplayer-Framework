"""Lists every version of every bundled server resource file that git history
has, the files as they are now, and what the list already had:
`apps/sixm-server/shipped-resources.txt`, one `<path> <sha256>` a line.

Except for retired resources now owned by hosts, the list only grows. A branch's history lacks versions that reached main by
a squash merge of another branch: made from history alone, the list lost 49
of them on a branch twice, and a server that had those files would no longer
have known them as stock.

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
def git(*args, binary=False):
    out = subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True).stdout
    return out if binary else out.decode()


def generate(folder_name, out_name):
    folder_path = f"apps/sixm-server/{folder_name}/"
    out = ROOT / f"apps/sixm-server/{out_name}-resources.txt"
    revision = sys.argv[1] if len(sys.argv) > 1 else "HEAD"
    seen = set()
    # What the list has stays, whatever this checkout's history holds.
    if out.exists():
        seen.update(tuple(line.split()) for line in out.read_text(encoding="utf-8").splitlines() if len(line.split()) == 2)
    blobs = {}
    for commit in git("rev-list", revision, "--", folder_path).split():
        for line in git("ls-tree", "-r", commit, "--", folder_path).splitlines():
            meta, path = line.split("\t", 1)
            _, kind, blob = meta.split()
            if kind == "blob" and not (folder_name == "optional" and path.endswith("/README.md")):
                blobs.setdefault(blob, set()).add(path[len(folder_path):])
    for blob, paths in blobs.items():
        text = git("cat-file", "blob", blob, binary=True).replace(b"\r\n", b"\n")
        digest = hashlib.sha256(text).hexdigest()
        seen.update((path, digest) for path in paths)
    # And the files as they are now, before they are committed.
    folder = ROOT / folder_path
    for file in folder.rglob("*"):
        if file.is_file() and not (folder_name == "optional" and file.name == "README.md"):
            text = file.read_bytes().replace(b"\r\n", b"\n")
            seen.add((file.relative_to(folder).as_posix(), hashlib.sha256(text).hexdigest()))
    # History also contains resources no longer bundled. Never reclaim a host copy.
    retired = ("jobs/", "garage/", "progress/")
    seen = {(path, digest) for path, digest in seen if not path.startswith(retired)}
    lines = [f"{path} {digest}" for path, digest in sorted(seen)]
    out.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(lines)} versions of {len({p for p, _ in seen})} files in {out.relative_to(ROOT)}")


if __name__ == "__main__":
    generate("resources", "shipped")
    generate("optional", "optional")
