import math


ROWS = "#wt-ext tbody tr > td:nth-of-type(5)"
PATH = "https://www.timeanddate.com/weather/singapore/singapore/ext"


def evaluate(runtime, page, step, timeout, movement):
    index = 2 if step in ("back", "backVerify") else 9
    target = runtime.inspect_target(page, ROWS, index, timeout)
    destination = target["path"].rstrip("/") == PATH
    matched = target["count"] >= 10 and target["shown"] and "singapore" in target["title"].lower()
    usable = target["state"] in ("interactive", "complete")
    ok = usable and destination and target["visible"] and target["status"] == 200 and matched
    if ok and step in ("act", "back"):
        dy = target["offset"]
        ok = math.isfinite(dy) and bool(runtime.lib.odin_pointer(page, 5, 460, 400, 0, 0, dy, 0))
        if ok:
            movement[index] = (target["scroll"], dy)
    elif step in ("verify", "backVerify"):
        before, distance = movement[index]
        delta = target["scroll"] - before
        ok = ok and target["hit"] and (abs(distance) < 1 or
                                       (delta * distance > 0 and abs(target["offset"]) < abs(distance)))
    return dict(status=target["status"], complete=target["state"] == "complete",
                interactive=target["state"] == "interactive", destination=destination,
                visible=target["visible"], matched=matched, ok=ok, scroll=target["scroll"])
