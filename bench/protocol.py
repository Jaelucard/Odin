"""The predeclared schedule and the checks shared by collection and replay."""

from collections import Counter
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
from typing import Any

WIDTH, HEIGHT = 1280, 800
SAMPLE_MS = 250
TOLERANCE_MS = 100
TARGET_PCT = 25
# Predeclared safeguards, not product requirements. See README for the rationale.
MAX_RELATIVE_SPREAD = 0.10
MAX_PAIR_SPREAD_PP = 10
METRIC = "sum(proc_pid_rusage(RUSAGE_INFO_V0).ri_phys_footprint) in bytes"
SHARING = "Darwin process-ledger charges summed once per PID. No manual shared-page deduction."
WINDOWS_METRIC = "sum(GetProcessMemoryInfo(PROCESS_MEMORY_COUNTERS_EX2).PrivateWorkingSetSize) in bytes"
WINDOWS_SHARING = "Private resident pages only, summed once per Job Object PID. PrivateUsage and SharedCommitUsage are separate commit data."
WINDOWS_MAX_LOAD = 80
WINDOWS_MIN_AVAILABLE = 2 * 1024 * 1024 * 1024
WINDOWS_MAX_CLOCK_RESOLUTION_S = 0.001
WINDOWS_RESAMPLE_MS = 60
ROLES = {"active": 5, "background": 3, "standby": 10, "dormant": 6}
SUITES = {
    # size, pairs, reference, candidate
    "scale-1": (1, 1, "chrome", "minimal-off"),
    "scale-8": (8, 1, "chrome", "minimal-off"),
    "baseline": (24, 2, "chrome", "minimal-off"),
    "policy": (24, 2, "minimal-off", "minimal-on"),
    "minimal-final": (24, 5, "chrome", "minimal-on"),
    "ui": (24, 2, "minimal-on", "full-on"),
    "final": (24, 5, "chrome", "full-on"),
    "stress": (38, 1, "chrome", "full-on"),
}
SAVER = {"state": 2, "aggressiveness": 1}
# A new P2 release needs its own baseline. Fail before opening any browser.
FIXTURE_REVISION = 2
FREEZE_SHA256 = "132a9c1a3879c03128223e2db8ac20777296b0c9323841b148d0adcea0b3c797"


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def integer(value: Any, minimum: int = 0) -> bool:
    return type(value) is int and value >= minimum


def release_eligible(variant, task):
    """Use the frozen role, never the role a browser claims after selection."""
    if task["protected"] or not task["reload_safe"]:
        return False
    if variant == "chrome":
        # Memory Saver can discard a hidden page from the frequent-use group.
        return task["role"] != "background"
    return variant in {"minimal-on", "full-on"} and task["role"] in {"standby", "dormant"}


def canonical(obj: Any) -> str:
    return json.dumps(obj, allow_nan=False, sort_keys=True, separators=(",", ":"))


def strict_json(data: str | bytes) -> Any:
    def unique(pairs):
        result = dict(pairs)
        require(len(result) == len(pairs), "duplicate JSON field")
        return result

    def reject(number):
        raise ValueError(f"non-finite number {number}")

    return json.loads(data, object_pairs_hook=unique, parse_constant=reject)


_DIGEST_CACHE: dict[Path, tuple[tuple[int, int, int, int, int], str]] = {}


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cached_digest(path: Path) -> str:
    resolved = path.resolve(strict=True)
    st = resolved.stat()
    identity = (st.st_dev, st.st_ino, st.st_size, st.st_mtime_ns, st.st_ctime_ns)
    if st.st_dev and st.st_ino:
        entry = _DIGEST_CACHE.get(resolved)
        if entry is not None and entry[0] == identity:
            return entry[1]
    value = digest(resolved)
    if st.st_dev and st.st_ino:
        _DIGEST_CACHE[resolved] = (identity, value)
    return value


def _bundle_digest(root: Path, files: list[Path]) -> str:
    entries = []
    seen = set()
    for file in sorted(files, key=lambda item: item.relative_to(root).as_posix().lower()):
        require(file.is_file(), f"missing media component {file}")
        rel = file.relative_to(root).as_posix().lower()
        require(rel not in seen, f"ambiguous media component {rel}")
        seen.add(rel)
        entries.append([rel, cached_digest(file)])
    return hashlib.sha256(canonical(entries).encode()).hexdigest()


def windows_media_components(media_prefix: str | Path | None = None) -> dict[str, str]:
    raw = os.environ.get("ODIN_MEDIA_PREFIX") if media_prefix is None else str(media_prefix)
    require(bool(raw) and Path(raw).is_absolute(),
            "set ODIN_MEDIA_PREFIX to an absolute Windows media prefix")
    candidate = Path(raw)
    require(candidate.is_dir(), "ODIN_MEDIA_PREFIX is not a directory")
    media = candidate.resolve(strict=True)
    bin_dir = media / "bin"
    plugin_dir = media / "lib" / "gstreamer-1.0"
    scanner = media / "libexec" / "gstreamer-1.0" / "gst-plugin-scanner.exe"
    require((bin_dir / "gstreamer-1.0-0.dll").is_file(),
            "missing GStreamer runtime DLL in ODIN_MEDIA_PREFIX")
    require(plugin_dir.is_dir(), "missing GStreamer plugin directory in ODIN_MEDIA_PREFIX")
    require(scanner.is_file(), "missing gst-plugin-scanner.exe in ODIN_MEDIA_PREFIX")
    if media_prefix is None:
        for blocked in ("GST_PLUGIN_PATH_1_0", "GST_PLUGIN_PATH",
                        "GST_PLUGIN_SYSTEM_PATH", "GST_PLUGIN_SCANNER"):
            require(not os.environ.get(blocked), f"unexpected {blocked} override")
        plugin_env = os.environ.get("GST_PLUGIN_SYSTEM_PATH_1_0")
        if plugin_env:
            require(Path(plugin_env).is_dir() and Path(plugin_env).resolve(strict=True) == plugin_dir,
                    "GST_PLUGIN_SYSTEM_PATH_1_0 mismatches ODIN_MEDIA_PREFIX")
        scanner_env = os.environ.get("GST_PLUGIN_SCANNER_1_0")
        if scanner_env:
            require(Path(scanner_env).is_file() and Path(scanner_env).resolve(strict=True) == scanner,
                    "GST_PLUGIN_SCANNER_1_0 mismatches ODIN_MEDIA_PREFIX")
    bin_dlls = [file for file in bin_dir.iterdir() if file.is_file() and file.suffix.lower() == ".dll"]
    plugin_dlls = [file for file in plugin_dir.iterdir()
                   if file.is_file() and file.suffix.lower() == ".dll"]
    require(bool(bin_dlls), "missing GStreamer bin DLLs")
    require(bool(plugin_dlls), "missing GStreamer plugin DLLs")
    return {
        "media:bin": _bundle_digest(media, bin_dlls),
        "media:plugins": _bundle_digest(media, plugin_dlls),
        "media:scanner": cached_digest(scanner),
    }


def odin_components(executable: Path, media_prefix: str | Path | None = None) -> dict:
    """The app loads Servo and, in policy builds, recovery as separate dylibs."""
    if executable.suffix.lower() == ".exe":
        folder = executable.parent
        adjacent = sorted(
            (file for file in folder.iterdir() if file.is_file() and file.suffix.lower() == ".dll"),
            key=lambda item: item.name.lower(),
        )
        files = [folder / "manifest.json", *adjacent]
        require(len({file.name.lower() for file in files}) == len(files), "ambiguous Odin components")
        result = {file.name.lower(): cached_digest(file) for file in files}
        result.update(windows_media_components(media_prefix))
        return result
    contents = executable.parent.parent
    framework_dir = contents / "Frameworks"
    files = [contents / "Resources" / "manifest.json", *sorted(framework_dir.glob("libodin*.dylib"))]
    return {file.name: digest(file) for file in files}


def workload_digest(root: Path, version: str) -> str:
    """Bind a series to P2's actual inputs, including JS and the independent checker."""
    content = (root / "freeze.json").read_bytes().replace(b"\r\n", b"\n")
    fingerprint = hashlib.sha256(content).hexdigest()
    frozen = strict_json(content)
    require(frozen["workload_version"] == version and frozen.get("fixture_revision") == FIXTURE_REVISION
            and fingerprint == FREEZE_SHA256, "expected P2 workload v1, fixture revision 2")
    observed = {}
    for name in ("driver.py", "fixtures.py", "manifest.json", "page.js", "server.py"):
        path = root / name
        data = path.read_bytes().replace(b"\r\n", b"\n")
        observed[name] = hashlib.sha256(data).hexdigest()
    require(frozen["sha256"] == observed, "P2 frozen inputs changed")
    return fingerprint


@dataclass(frozen=True)
class Workload:
    driver: Any
    data: dict
    tasks: list[dict]
    fingerprint: str

    @classmethod
    def load(cls, size: int) -> "Workload":
        from workload import driver

        data = driver.load_manifest()
        require(str(size) in data["sessions"], f"P2 has no {size}-tab session")
        return cls(driver, data, driver.session(data, size),
                   workload_digest(Path(driver.__file__).parent, data["workload_version"]))

    def __post_init__(self):
        require(isinstance(self.version, str) and self.version.strip(), "missing workload version")
        require(integer(self.data["slot_ms"], 1) and self.data["slot_ms"] % SAMPLE_MS == 0,
                "slot must consist of whole sampling intervals")
        require(integer(self.data["settle_ms"], 1) and self.data["cycles"] == 2,
                "a settle period and two return cycles are required")
        ids = [t["id"] for t in self.tasks]
        require(len(set(ids)) == len(ids) and ids == self.data["sessions"][str(len(ids))],
                "session has duplicate or out-of-order tasks")
        require(len({t["id"] for t in self.data["tasks"]}) == len(self.data["tasks"]),
                "duplicate manifest task")
        if len(ids) == 24:
            require(Counter(t["role"] for t in self.tasks) == ROLES, "wrong 24-tab role mix")
        last = -self.data["slot_ms"]
        for task in self.tasks:
            require(isinstance(task["id"], str) and task["id"] and task["role"] in ROLES,
                    "missing id or invalid role")
            require(re.fullmatch(r"/(?!/)[^\s\\]*", task["page"]), "expected a local page path")
            require(integer(task["at_ms"]) and task["at_ms"] >= last + self.data["slot_ms"]
                    and task["at_ms"] % SAMPLE_MS == 0 and integer(task["timeout_ms"], 1),
                    f"invalid slot or timeout for {task['id']}")
            last = task["at_ms"]
            require(type(task["protected"]) is bool and type(task["reload_safe"]) is bool
                    and isinstance(task["protection"], list)
                    and bool(task["protection"]) == task["protected"],
                    f"incomplete protection metadata for {task['id']}")
            require(isinstance(task["expected"], dict) and task["expected"]
                    and task["check"] == "state" and isinstance(task["setup"], list)
                    and isinstance(task["actions"], list) and task["actions"],
                    f"missing expected state or actions for {task['id']}")

    @property
    def version(self) -> str:
        return self.data["workload_version"]

    @property
    def cycle_ms(self) -> int:
        return self.tasks[-1]["at_ms"] + self.data["slot_ms"]

    @property
    def duration_ms(self) -> int:
        return self.cycle_ms * self.data["cycles"]

    def schedule(self):
        for cycle in range(1, self.data["cycles"] + 1):
            for task in self.tasks:
                yield cycle, task, (cycle - 1) * self.cycle_ms + task["at_ms"]

    def controls(self, system="Darwin") -> dict:
        require(system in {"Darwin", "Windows"}, "unsupported measurement platform")
        result = {
            "workload_version": self.version, "freeze_sha256": self.fingerprint,
            "fixture_revision": FIXTURE_REVISION,
            "manifest_sha256": self.driver.MANIFEST_SHA256,
            "tabs": len(self.tasks), "ids": [task["id"] for task in self.tasks],
            "cycles": self.data["cycles"], "settle_ms": self.data["settle_ms"],
            "interval_ms": [0, self.duration_ms], "sample_ms": SAMPLE_MS,
            "max_lateness_ms": TOLERANCE_MS, "metric": METRIC, "shared_memory": SHARING,
            "cache": "empty test profile, one verified setup pass, no warmup reload",
            "filtering": "loopback fixtures, no extension or custom content filters",
            "width": WIDTH, "height": HEIGHT, "max_relative_spread": MAX_RELATIVE_SPREAD,
            "max_pair_spread_pp": MAX_PAIR_SPREAD_PP,
        }
        if system == "Windows":
            result.update(metric=WINDOWS_METRIC, shared_memory=WINDOWS_SHARING,
                          max_memory_load_pct=WINDOWS_MAX_LOAD, min_available_phys_bytes=WINDOWS_MIN_AVAILABLE,
                          max_clock_resolution_s=WINDOWS_MAX_CLOCK_RESOLUTION_S)
        return result


def order(suite: str):
    _, pairs, reference, candidate = SUITES[suite]
    for pair in range(1, pairs + 1):
        sequence = (reference, candidate) if pair % 2 else (candidate, reference)
        for position, variant in enumerate(sequence, 1):
            yield {"pair": pair, "position": position, "variant": variant}


def slot_samples(samples: list[dict], at_ms: int, slot_ms: int):
    """Embed compact references to the full raw snapshots, by scheduled working slot."""
    return [{"at_ms": s["at_ms"], "bytes": s["bytes"]} for s in samples
            if at_ms <= s["at_ms"] < at_ms + slot_ms]
