"""Run the Servo C ABI as a separate, disposable process per functional check."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

from bench.temporary import owned_directory
from .servo_api import engine, exercise, public, public_cases


def single(library, name, remote):
    def record(step, value):
        print("ODIN-CHECK " + json.dumps({"step": step, "value": value}, separators=(",", ":")), flush=True)
    with engine(library) as runtime:
        if remote:
            record("public", public(runtime, public_cases()[name]))
        elif name.startswith("tabs"):
            from .servo_session import smoke
            smoke(runtime, int(name[4:]), record)
        else:
            exercise(runtime, name, record)
    record("exit", True)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--library", type=Path, required=True)
    cli.add_argument("--suite", choices=["fixtures", "public", "sessions"], default="fixtures")
    cli.add_argument("--revision", required=True)
    cli.add_argument("--out", type=Path, required=True)
    cli.add_argument("--case", nargs="+")
    cli.add_argument("--single", help=argparse.SUPPRESS)
    args = cli.parse_args()
    if not re.fullmatch("[a-f0-9]{40}", args.revision):
        cli.error("use the full source revision")
    library = args.library.resolve(strict=True)
    remote = args.suite == "public"
    allowed = list(public_cases()) if remote else ["input", "history", "forms", "release", "diagnostics", "t06", "t08", "t07"]
    if args.suite == "sessions":
        allowed = ["tabs1", "tabs8", "tabs24", "tabs38"]
    if args.single in allowed:
        single(library, args.single, remote)
        return 0
    if args.single or any(case not in allowed for case in args.case or []):
        cli.error("unknown case")
    sha = hashlib.sha256()
    with library.open("rb") as file:
        for chunk in iter(lambda: file.read(2**20), b""):
            sha.update(chunk)
    failures = 0
    args.out.mkdir(parents=True, exist_ok=False)
    with (args.out / "adapter.jsonl").open("x", encoding="utf-8") as report:
        for name in args.case or allowed:
            row = dict(kind="servo-abi", platform=platform.system(), arch=platform.machine(),
                       revision=args.revision, library_sha256=sha.hexdigest(), case=name,
                       suite=args.suite, outcome="failed")
            body_done = False
            try:
                with owned_directory(prefix="odin-abi-") as root:
                    env = dict(os.environ, HOME=root, TMPDIR=root, XDG_DATA_HOME=root, XDG_CACHE_HOME=root, XDG_RUNTIME_DIR=root,
                               GST_REGISTRY_1_0=os.path.join(root, "gst.db"), PYTHONDONTWRITEBYTECODE="1")
                    if os.name == "nt":
                        env.update(USERPROFILE=root, LOCALAPPDATA=root, APPDATA=root, TEMP=root, TMP=root)
                    try:
                        result = subprocess.run([sys.executable, "-m", "checks.adapter", *sys.argv[1:],
                                                 "--single", name], env=env, capture_output=True,
                                                timeout=300 if args.suite == "sessions" else 70)
                        row["exit"] = result.returncode
                        if not remote:
                            (args.out / (name + ".log")).write_bytes(result.stderr)
                        steps = [json.loads(line[11:]) for line in result.stdout.splitlines()
                                 if line.startswith(b"ODIN-CHECK ")]
                        row["steps"] = steps
                        if not result.returncode and steps and steps[-1] == {"step": "exit", "value": True}:
                            row["outcome"] = steps[0]["value"]["outcome"] if remote else "passed"
                        elif not remote:
                            print(result.stderr.decode(errors="replace")[-800:])
                    except subprocess.TimeoutExpired:
                        row["error"] = "process timeout"
                    body_done = True
            except OSError as error:
                if not body_done:
                    raise
                row["outcome"] = "failed"
                detail = f"cleanup failed: {error}"
                row["error"] = f"{row['error']}; {detail}" if "error" in row else detail
            failures += int(row["outcome"] == "failed")
            print(json.dumps(row, separators=(",", ":")), file=report, flush=True)
            print(name, row["outcome"], flush=True)
    return int(failures > 0)


if __name__ == "__main__":
    raise SystemExit(main())
