"""Check fixture controls and journal anchoring on desktop and narrow viewports."""

import argparse
import base64
import json
from pathlib import Path

from .check_chrome import step
from .chrome import launch
from .driver import load_manifest, session
from .server import serve

LAYOUT = """(() => {
  const controls = document.querySelectorAll('button,input,textarea,summary,a,audio,canvas,svg');
  return {
    fits: document.documentElement.scrollWidth <= innerWidth &&
      Array.from(controls).every(el => {
        const rect = el.getBoundingClientRect();
        return rect.left >= 0 && rect.right <= innerWidth;
      }),
    bar: document.querySelector('.bar')?.getBoundingClientRect().height
  };
})()"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--screenshots", type=Path, help="Optional new folder for synthetic pages")
    args = parser.parse_args()
    args.output.parent.mkdir(parents=True, exist_ok=True)
    if args.screenshots:
        args.screenshots.mkdir(parents=True)
    tasks = session(load_manifest(), 38)
    failures = 0
    with args.output.open("x", encoding="utf-8", newline="\n") as out, serve() as origin, launch() as b:
        tab = b.tab()
        for width in (320, 360, 390, 412, 480, 640, 1280):
            tab.call("Emulation.setDeviceMetricsOverride", {
                "width": width, "height": 844, "deviceScaleFactor": 1, "mobile": False
            })
            for task in tasks:
                journal = task["kind"] == "journal"
                if width not in (320, 390, 1280) and not journal:
                    continue
                tab.navigate(origin + task["page"])
                state, errors = step(tab, origin, task, None, None)
                before = tab.evaluate(LAYOUT)
                row = {"id": task["id"], "width": width, "chrome": b.product}
                if journal:
                    for action in (task["setup"] + task["actions"])[:2]:
                        state, issues = step(tab, origin, task, action, state)
                        errors.extend(issues)
                    row.update(y=state["y"], mark=state["mark"], before=before["bar"])
                after = tab.evaluate(LAYOUT)
                row.update(after)
                if not before["fits"] or not after["fits"]:
                    errors.append("horizontal overflow")
                if journal and before["bar"] != after["bar"]:
                    errors.append("mark changed toolbar height")
                if args.screenshots and task["id"] in ("t01", "t03", "t07", "t11", "t16"):
                    png = tab.call("Page.captureScreenshot", {"format": "png"})["data"]
                    (args.screenshots / f"{task['id']}-{width}.png").write_bytes(base64.b64decode(png))
                print(json.dumps(row | {"errors": errors}, separators=(",", ":")), file=out, flush=True)
                if errors:
                    print("FAIL", row, errors)
                    failures += 1
        exceptions = sum(b.exceptions.values())
        print(f"{failures} layout failures, {exceptions} uncaught page exceptions")
        return int(bool(failures or exceptions))


if __name__ == "__main__":
    raise SystemExit(main())
