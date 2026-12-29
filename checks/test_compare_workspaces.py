import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from .compare_workspaces import compare, read_trace


class WorkspaceComparison(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def save(self, name, port, key, *, revision="a", edit=None):
        url = f"http://127.0.0.1:{port}/page/t19?q=1#top"
        page = dict(id=key, url=url, generation=1, load="Failed", failure="HTTP 503",
                    visible=True, focused=False, mounted=False, possibleEdits=False, keep="automatic")
        prior = dict(pages=[page], current=key, address=url, editingAddress=False,
                     switcher=False, split=False, links=[dict(id=name, url=url)])
        live = dict(page, generation=2, load="Loaded", failure="", mounted=True, focused=True)
        after = dict(prior, pages=[live], links=[])
        steps = [("launch", {"build": revision}), ("failed", prior), ("retry", after), ("passed", True)]
        if edit:
            edit(steps)
        path = self.root / name
        with path.open("w", encoding="utf-8") as file:
            for step, value in steps:
                print(json.dumps(dict(kind="untimed-workflow", revision=revision, step=step, value=value)), file=file)
        return path

    def test_ports_and_generated_keys_vary_but_page_identity_must_survive_retry(self):
        first = read_trace(self.save("first", 32000, "tab-A"))
        other = read_trace(self.save("other", 44000, "tab-B"))
        self.assertEqual(compare(first, other), [])

        def replace(steps):
            after = steps[2][1]
            after["current"] = after["pages"][0]["id"] = "replacement"

        changed = read_trace(self.save("changed", 44000, "tab-B", edit=replace))
        self.assertEqual(compare(first, changed), ["retry"])

    def test_catches_state_drift_and_rejects_incomparable_traces(self):
        base = read_trace(self.save("first", 32000, "tab-A"))
        for field, value in (("generation", 1), ("possibleEdits", True), ("focused", False),
                             ("url", "http://127.0.0.1:32000/page/t19?q=2#top")):
            with self.subTest(field=field):
                changed = self.save("changed", 32000, "tab-A",
                                    edit=lambda steps: steps[2][1]["pages"][0].update({field: value}))
                self.assertEqual(compare(base, read_trace(changed)), ["retry"])
        for change in (lambda steps: steps.pop(), lambda steps: steps.insert(1, ("failure", "timeout")),
                       lambda steps: steps.insert(1, steps[1])):
            with self.assertRaises(ValueError):
                read_trace(self.save("invalid", 44000, "tab-B", edit=change))
        with self.assertRaises(ValueError):
            compare(base, read_trace(self.save("different", 44000, "tab-B", revision="b")))
        with self.assertRaises(ValueError):
            compare(base, read_trace(self.save("missing", 44000, "tab-B", edit=lambda steps: steps.pop(1))))
