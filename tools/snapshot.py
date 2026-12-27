"""Encode committed test sources for private, bounded T3 messages. No working files."""
import argparse
import base64
import difflib
import hashlib
import io
import json
from pathlib import Path
import subprocess
import tarfile
import zlib

from receive import crate_lock, digest


def git(*args):
    return subprocess.check_output(["git", *args])


def sources(rev, paths):
    raw = git("archive", "--format=tar", rev, "--", *paths)
    with tarfile.open(fileobj=io.BytesIO(raw)) as archive:
        for member in archive:
            if member.isdir():
                continue
            if not member.isfile() or member.name.startswith(("planning/", ".git", "out/", ".local/")):
                raise ValueError(member.name)
            if Path(member.name).suffix not in {
                ".swift", ".rs", ".toml", ".lock", ".sh", ".json", ".js", ".html", ".css",
                ".h", ".c", ".m", ".py", ".md", ".plist", ".txt", ".svg", ".tsv", ".csv",
            }:
                raise ValueError(f"Not an approved text source: {member.name}")
            yield member.name, archive.extractfile(member).read().decode("utf-8")


def delta(base, content):
    before = base.splitlines(keepends=True)
    after = content.splitlines(keepends=True)
    return [[i, j] if op == "equal" else "".join(after[k:l])
            for op, i, j, k, l in difflib.SequenceMatcher(None, before, after).get_opcodes()
            if op != "delete"]


def encode(rev, paths, prior, crate):
    files = {}
    for name, content in sources(rev, paths):
        sha = digest(content.encode())
        if prior and subprocess.run(["git", "cat-file", "-e", f"{prior}:{name}"],
                                    stderr=subprocess.DEVNULL).returncode == 0:
            base = git("show", f"{prior}:{name}").decode()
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
    cli.add_argument("--out", type=Path, required=True)
    cli.add_argument("--crate", type=Path, default=Path(".local/servo.crate"))
    args = cli.parse_args()
    resolve = lambda ref: git("rev-parse", "--verify", ref + "^{commit}").decode().strip()
    rev = resolve(args.rev)
    packed = encode(rev, args.paths, resolve(args.prior) if args.prior else None, args.crate)
    args.out.parent.mkdir(exist_ok=True, parents=True)
    data = base64.b64encode(packed)
    args.out.write_bytes(data)
    print(json.dumps({"revision": rev, "sha256": hashlib.sha256(packed).hexdigest(),
                      "base64": len(data), "file": str(args.out)}))


if __name__ == "__main__":
    main()
