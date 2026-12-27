"""Jae diagnostic. Isolate mouse hit tests on dynamically inserted form buttons."""
import json
import sys
import time
from checks import native_ordinary, servo_api
from checks.servo_api import engine, exercise

original = native_ordinary.form_script


def instrument(method):
    extra = """
        window.probe = [];
        for (const type of ["mousemove","pointerdown","mousedown","mouseup","click","submit"]) {
            document.addEventListener(type,e=>probe.push([type,e.target.tagName,e.target.id]),true);
        }
    """
    return original(method).replace("return button.getBoundingClientRect()", extra + "return button.getBoundingClientRect()")


if "--probe" in sys.argv:
    native_ordinary.form_script = instrument

if "--paint" in sys.argv:
    base_click = servo_api.Engine.click

    def painted(engine, view, selector):
        engine.expect(view, lambda state: state is True, "button available", """JSON.stringify((()=>{
            const button = document.querySelector("#ordinary-submit");
            const rect = button.getBoundingClientRect();
            return document.elementFromPoint(rect.x+rect.width/2,rect.y+rect.height/2)===button;
        })())""")
        base_click(engine, view, selector)

    servo_api.Engine.click = painted

with engine("/src/target/debug/libodin_engine.so") as runtime:
    for i in range(int(sys.argv[1])):
        events = []
        outcome = {"attempt": i+1, "diagnostics": sys.argv[2:], "events":events}
        try:
            exercise(runtime, "forms", lambda label, result: events.append([label, result]))
            outcome["status"] = "passed"
        except Exception as error:
            outcome["status"] = "failed"
            outcome["error"] = str(error)
            view = runtime.visible
            outcome["frame"] = runtime.frames.get(view)
            outcome["ready"] = runtime.lib.odin_ready(view)
            if outcome["ready"]:
                try:
                    outcome["last"] = runtime.evaluate(view, """JSON.stringify((()=>{
                        const b=document.querySelector('#ordinary-submit');
                        const r=b?.getBoundingClientRect();
                        const hit=r?document.elementFromPoint(r.x+r.width/2,r.y+r.height/2):null;
                        return {events:window.probe, path:location.pathname, ready:document.readyState,
                            focused:document.activeElement?.id, target:hit?.id, width:r?.width, height:r?.height};
                    })())""")
                except Exception as exc:
                    outcome["lastError"] = str(exc)
            if view:
                runtime.close(view)
        print(json.dumps(outcome,separators=(",",":")),flush=True)
