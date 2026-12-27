"""Encode committed test sources for private, bounded T3 messages. No working files."""
import argparse
import base64
import difflib
import hashlib
import json
from pathlib import Path
import subprocess
import zlib

from receive import crate_lock, digest


def git(*args):
    return subprocess.check_output(["git", *args])


def sources(rev, paths):
    # git archive can apply checkout line endings on Windows. Use committed blobs.
    for entry in git("ls-tree", "-rz", rev, "--", *paths).decode().split("\0"):
        if not entry:
            continue
        meta, name = entry.split("\t", 1)
        mode, kind, oid = meta.split()
        if mode not in ("100644", "100755") or kind != "blob" or name.startswith(("planning/", ".git", "out/", ".local/")):
            raise ValueError(name)
        if Path(name).suffix not in {
            ".swift", ".rs", ".toml", ".lock", ".sh", ".json", ".js", ".html", ".css",
            ".h", ".c", ".m", ".py", ".md", ".plist", ".txt", ".svg", ".tsv", ".csv",
        }:
            raise ValueError(f"Not an approved text source: {name}")
        yield name, git("cat-file", "blob", oid).decode("utf-8")


def delta(base, content):
    before = base.splitlines(keepends=True)
    after = content.splitlines(keepends=True)
    return [[i, j] if op == "equal" else "".join(after[k:l])
            for op, i, j, k, l in difflib.SequenceMatcher(None, before, after).get_opcodes()
            if op != "delete"]


def encode(rev, paths, prior, crate, snapshots=Path(".local/snapshots")):
    files = {}
    for name, content in sources(rev, paths):
        sha = digest(content.encode())
        # An earlier test packet can be a small subset of the earlier Git tree.
        # Reference only bytes verified and materialized in that packet.
        existing = snapshots / prior / name if prior else None
        if existing and existing.is_file():
            base = git("show", f"{prior}:{name}")
            if base != existing.read_bytes():
                raise ValueError("Prior local packet no longer matches " + name)
            base = base.decode()
            diff = delta(base, content)
            if len(json.dumps(diff)) < len(content):
                files[name] = [sha, prior, diff]
                continue
        if name == "Cargo.lock":
            files[name] = [sha, "servo", delta(crate_lock(crate), content)]
        else:
            files[name] = [sha, "", content]
    if not files:
        raise ValueError("No source files selected")
    data = json.dumps(dict(revision=rev, files=files), sort_keys=True,
                      ensure_ascii=False, separators=(",", ":")).encode()
    return zlib.compress(data, 9)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("paths", nargs="+")
    cli.add_argument("--rev", default="HEAD")
    cli.add_argument("--prior")
    cli.add_argument("--snapshots", type=Path, default=Path(".local/snapshots"))
    cli.add_argument("--out", type=Path, required=True)
    cli.add_argument("--crate", type=Path, default=Path(".local/servo.crate"))
    args = cli.parse_args()
    resolve = lambda ref: git("rev-parse", "--verify", ref + "^{commit}").decode().strip()
    rev = resolve(args.rev)
    packed = encode(rev, args.paths, resolve(args.prior) if args.prior else None, args.crate, args.snapshots)
    args.out.parent.mkdir(exist_ok=True, parents=True)
    data = base64.b64encode(packed)
    args.out.write_bytes(data)
    print(json.dumps({"revision": rev, "sha256": hashlib.sha256(packed).hexdigest(),
                      "base64": len(data), "file": str(args.out)}))


if __name__ == "__main__":
    main()
