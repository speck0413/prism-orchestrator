#!/usr/bin/env python3
"""Regenerate src/factory_history.txt: the hashes of every prior factory version of each prompt,
agent, scaffold and workflow file, taken from the git history of the factory folders.

PRISM uses the list to recognise, in workspaces created before it recorded factory hashes
(.prism/state/factory-hashes.json), a file that is an untouched older default so it can be
upgraded. Re-run this at every release (before tagging, on a full clone) and commit the result:

    python3 scripts/factory_history.py

The hash is FNV-1a 64-bit over the file bytes with CRLF normalised to LF, the same as
`factory_files::hash_bytes` in Rust. Output format, one line per file, sorted:

    <workspace-relative path> <hash> <hash> ...
"""
import os
import subprocess
import sys

DIRS = [".prism/prompts", ".prism/agents", ".prism/scaffolds", ".prism/workflows", ".prism/design"]
OFFSET = 0xCBF29CE484222325
PRIME = 0x100000001B3
MASK = 0xFFFFFFFFFFFFFFFF


def fnv(data: bytes) -> str:
    h = OFFSET
    for b in data.replace(b"\r\n", b"\n"):
        h = ((h ^ b) * PRIME) & MASK
    return f"{h:016x}"


def git(*args: str) -> bytes:
    return subprocess.run(["git", *args], check=True, stdout=subprocess.PIPE).stdout


def main() -> None:
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    os.chdir(root)
    commits = git("log", "--format=%H", "--", *DIRS).decode().split()
    by_path: dict = {}
    blob_hash: dict = {}
    for commit in commits:
        listing = git("ls-tree", "-r", commit, "--", *DIRS).decode()
        for line in listing.splitlines():
            meta, path = line.split("\t", 1)
            blob = meta.split()[2]
            if blob not in blob_hash:
                blob_hash[blob] = fnv(git("cat-file", "blob", blob))
            by_path.setdefault(path, set()).add(blob_hash[blob])
    out = os.path.join(root, "src", "factory_history.txt")
    with open(out, "w", newline="\n") as f:
        for path in sorted(by_path):
            f.write(path + " " + " ".join(sorted(by_path[path])) + "\n")
    print(f"wrote {out}: {len(by_path)} files, {len(commits)} commits", file=sys.stderr)


if __name__ == "__main__":
    main()
