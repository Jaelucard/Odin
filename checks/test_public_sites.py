import hashlib
import json
import shutil
import subprocess
import unittest
from unittest.mock import Mock, patch

from . import forecast, public_sites as survey


OK = dict(status=200, complete=True, visible=True, destination=True, matched=True, ok=True)


class PublicSites(unittest.TestCase):
    def test_original_survey_is_frozen_across_versions(self):
        first = survey.tasks("original")
        survey.tasks("corrected")
        raw = (json.dumps(list(first.values()), separators=(",", ":")) + "\n").encode()
        self.assertEqual(hashlib.sha256(raw).hexdigest(), survey.ORIGINAL)
        self.assertEqual(len(first), 24)

    @patch.object(survey.time, "sleep")
    def test_document_replacement_retries_reads_only(self, sleep):
        changed = RuntimeError("Document changed during JavaScript evaluation")
        pending = RuntimeError("Document is not ready for JavaScript")
        read = Mock(side_effect=[changed, pending, OK, OK, changed, OK, OK, OK])
        row = {"case": "reddit"}
        survey.run_steps(read, row, True)
        self.assertEqual(row["outcome"], "passed")
        self.assertEqual([call.args[0] for call in read.call_args_list],
                         ["ready", "ready", "ready", "act", "verify", "verify", "back", "backVerify"])
        for prefix in ([], [OK], [OK, OK, OK]):
            call = Mock(side_effect=prefix + [changed])
            with self.assertRaises(RuntimeError):
                survey.run_steps(call, {"case": "reddit"}, bool(prefix))
            self.assertEqual(call.call_count, len(prefix) + 1)

    @patch.object(survey.time, "sleep")
    def test_read_retries_share_one_deadline(self, sleep):
        row = {"case": "reddit"}
        with patch.object(survey.time, "monotonic", side_effect=[0, 0, 4, 9]):
            read = Mock(side_effect=RuntimeError("Document is not ready for JavaScript"))
            survey.run_steps(read, row, True)
        self.assertEqual(row["outcome"], "task timeout")
        self.assertEqual([call.args[1] for call in read.call_args_list], [8, 4])

    def test_access_restrictions_do_not_count_as_missing_content(self):
        for response, outcome in ((dict(OK, status=403), "access denied"),
                                  (dict(OK, challenge=True), "human verification")):
            row = {"case": "reddit"}
            evaluate = Mock(return_value=response)
            survey.run_steps(evaluate, row, True)
            self.assertEqual(row["outcome"], outcome)
            self.assertEqual(evaluate.call_count, 1)

    def test_late_result_cannot_pass_the_corrected_task(self):
        row = {"case": "reddit"}
        with patch.object(survey.time, "monotonic", side_effect=[1, 2, 10]):
            survey.run_steps(Mock(return_value=OK), row, True)
        self.assertEqual(row["outcome"], "task timeout")

    @patch.object(survey.time, "sleep")
    def test_replacement_needs_engine_pump_and_poll_before_read(self, sleep):
        runtime = Mock()
        runtime.lib.odin_poll.return_value = False
        runtime.lib.odin_ready.return_value = True
        runtime.lib.odin_interactive.return_value = True
        row = {"case": "reddit"}

        def read(page, script, timeout):
            if runtime.evaluate.call_count == 1:
                runtime.lib.odin_ready.return_value = False
                raise RuntimeError("Document changed during JavaScript evaluation")
            self.assertGreaterEqual(runtime.tick.call_count, 4)
            self.assertGreaterEqual(runtime.lib.odin_poll.call_count, 4)
            return OK

        def advance():
            if runtime.tick.call_count >= 4:
                runtime.lib.odin_ready.return_value = True

        runtime.tick.side_effect = advance
        runtime.evaluate.side_effect = read
        survey.check(runtime, survey.tasks("corrected")["reddit"], row, True)
        self.assertEqual(row["outcome"], "passed")
        self.assertEqual(row["read_retries"], 1)

    def test_forecast_requires_a_hit_on_each_target_and_never_scrolls_a_redirect(self):
        runtime = Mock()
        target = dict(status=200, state="interactive", path=forecast.PATH, title="Singapore",
                      visible=True, shown=True, count=15, hit=False, offset=315, scroll=0)
        runtime.inspect_target.return_value = target
        runtime.lib.odin_pointer.return_value = True
        movement = {}
        self.assertTrue(forecast.evaluate(runtime, 1, "act", 2, movement)["ok"])
        self.assertEqual(runtime.inspect_target.call_args.args[2], 9)
        self.assertFalse(forecast.evaluate(runtime, 1, "verify", 2, movement)["ok"])
        target.update(hit=True)
        self.assertFalse(forecast.evaluate(runtime, 1, "verify", 2, movement)["ok"])
        target.update(scroll=310, offset=5)
        self.assertTrue(forecast.evaluate(runtime, 1, "verify", 2, movement)["ok"])
        target.update(path="https://example.invalid/")
        self.assertFalse(forecast.evaluate(runtime, 1, "back", 2, movement)["ok"])
        self.assertEqual(runtime.inspect_target.call_args.args[2], 2)
        runtime.lib.odin_pointer.assert_called_once()

    def test_interactive_replacement_pumps_and_preserves_task_on_late_denial(self):
        runtime = Mock()
        runtime.lib.odin_interactive.return_value = False
        runtime.lib.odin_poll.return_value = False
        runtime.tick.side_effect = lambda: setattr(runtime.lib.odin_interactive, "return_value", True)
        row = {"case": "weather"}

        def load(*args):
            if args[-1]:
                row["task_started_early"] = True
            else:
                raise RuntimeError("HTTP 403")

        with patch.object(survey, "wait_for_load", side_effect=load), \
                patch.object(forecast, "evaluate", return_value=dict(OK, complete=False, interactive=True)):
            survey.check(runtime, survey.tasks("corrected")["weather"], row, True)
        runtime.tick.assert_called_once()
        self.assertEqual((row["outcome"], row["status"]), ("passed", 200))
        self.assertEqual((row["load"], row["load_status"]), ("failed", 403))

    def test_early_success_does_not_count_as_final_load(self):
        runtime = Mock()
        runtime.lib.odin_ready.return_value = False
        runtime.lib.odin_poll.return_value = False
        runtime.lib.odin_interactive.return_value = True
        row = {"case": "weather"}
        target = dict(OK, complete=False, interactive=True)
        def now():
            if not runtime.tick.called:
                return 0
            return 3 if runtime.tick.call_count <= 4 else 31

        with patch("checks.forecast.evaluate", return_value=target) as inspect, \
                patch.object(survey.time, "monotonic", side_effect=now):
            survey.check(runtime, survey.tasks("corrected")["weather"], row, True)
        self.assertEqual((row["outcome"], row["load"]), ("passed", "timeout"))
        self.assertNotIn("complete_ms", row)
        self.assertEqual([call.args[2] for call in inspect.call_args_list], list(survey.STEPS))
        runtime.evaluate.assert_not_called()

    @unittest.skipUnless(shutil.which("node"), "requires Node to run the page scripts offline")
    def test_corrected_targets_on_small_page_fixtures(self):
        cases = survey.tasks("corrected")
        scripts = {key: cases[key] for key in ("bbc", "reddit", "ikea")}
        fixture = r"""
        const tasks = JSON.parse(require("fs").readFileSync(0,"utf8"));
        const assert = require("node:assert/strict");
        const performance = {getEntriesByType:()=>[{responseStatus:200}]};
        const getComputedStyle = ()=>({visibility:"visible"});
        const document = {readyState:"complete", visibilityState:"visible", title:"Technology"};
        const box = {textContent:"A long enough title for the post", getBoundingClientRect:()=>({width:20,height:10})};
        let hit, location;
        const run = (key,step="ready")=>{
            location = new URL(tasks[key].url);
            return JSON.parse(eval(tasks[key].scripts[step]));
        };
        const card = i=>({...box,pathname:"/comments/"+i,scrollIntoView:()=>hit=i});
        document.querySelectorAll = ()=>Array.from({length:5},(_,i)=>({querySelector:()=>card(i)}));
        assert.equal(run("bbc","act").ok,true);
        assert.equal(hit,4);
        assert.equal(run("bbc","back").ok,true);
        assert.equal(hit,1);
        document.querySelectorAll = ()=>[card(1),card(1)];
        assert.equal(run("reddit").matched,false);
        document.querySelectorAll = ()=>[card(1),card(1),card(2)];
        assert.equal(run("reddit","act").ok,true);
        assert.equal(hit,2);
        document.title="Reddit - Prove your humanity";
        assert.equal(run("reddit").challenge,true);
        document.title="Office chairs";
        const price = {...box,innerText:"$159"};
        const grid = {querySelectorAll:()=>images,querySelector:()=>price};
        const images = Array.from({length:6},(_,i)=>({...card(i),parentElement:{
            parentElement:grid,querySelectorAll:()=>[images[i]],querySelector:()=>i===4?null:price}}));
        document.querySelectorAll = ()=>images;
        assert.equal(run("ikea").matched,false);
        images[4].parentElement.querySelector=()=>price;
        assert.equal(run("ikea").matched,true);
        """
        subprocess.run(["node", "-e", fixture], input=json.dumps(scripts), text=True, check=True, timeout=8)


if __name__ == "__main__":
    unittest.main()
