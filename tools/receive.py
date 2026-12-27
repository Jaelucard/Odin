"""Materialize a verified Odin source snapshot under snapshots/<commit>."""
import base64
import hashlib
import json
from pathlib import Path
import re
import sys
import tarfile
import zlib


def digest(data):
    return hashlib.sha256(data).hexdigest()


def crate_lock(crate):
    if digest(crate.read_bytes()) != "5de0c1cc3153484a47e50d950e9e03c2b9137e38bb18914005bdb0b141973e4f":
        raise ValueError("Need unmodified servo-0.9.0.crate")
    with tarfile.open(crate) as archive:
        return archive.extractfile("servo-0.9.0/Cargo.lock").read().decode()


def revision(value):
    if not re.fullmatch("[0-9a-f]{40}", value):
        raise ValueError("Bad revision")
    return value


def unpack(packet, sha, root, crate):
    data = base64.b64decode(packet.strip(), validate=True)
    if digest(data) != sha:
        raise ValueError("Snapshot integrity check failed")
    spec = json.loads(zlib.decompress(data))
    rev = revision(spec["revision"])
    dest = root / rev
    verified = {}
    for name, (wanted, base, value) in spec["files"].items():
        if not re.fullmatch("[a-zA-Z0-9_./+-]+", name) or ".." in name or name.startswith(("/", ".")):
            raise ValueError("Unsafe path")
        if base:
            text = crate_lock(crate) if base == "servo" else (root / revision(base) / name).read_bytes().decode()
            lines = text.splitlines(keepends=True)
            value = "".join(block if isinstance(block, str) else "".join(lines[slice(*block)]) for block in value)
        if digest(value.encode()) != wanted:
            raise ValueError("Source hash mismatch for " + name)
        verified[name] = value.encode()
    dest.mkdir(parents=True, exist_ok=False)
    for name, data in verified.items():
        (dest / name).parent.mkdir(parents=True, exist_ok=True)
        (dest / name).write_bytes(data)
    (dest / "REVISION").write_text(rev + "\n")
    print("VERIFIED", rev, len(verified), "files", sha)
    return dest


if __name__ == "__main__":
    unpack(Path(sys.argv[1]).read_bytes(), sys.argv[2], Path("snapshots"), Path("servo.crate"))
