import ctypes as c
import sys
import time

from .servo_api import Engine, Frame, require


COLORS = {
    "a": ("ff0000", "0000ff"),
    "b": ("00ff00", "ff00ff"),
    "c": ("ffff00", "00ffff"),
}
PIXELS = {name: tuple(bytes.fromhex(color + "ff") for color in colors)
          for name, colors in COLORS.items()}
STATE = "JSON.stringify([innerWidth,innerHeight,devicePixelRatio,document.visibilityState])"
SCROLL = "JSON.stringify([paneScroll.scrollTop,wheels])"


class Probe(Engine):
    def __init__(self, path):
        super().__init__(path)
        self.views = {}
        self.shown = set()
        self.focus = None

    def new(self, name, width, height, scale, show):
        page = self.must(self.lib.odin_open(self.raw, 1, b"about:blank", False, width, height, scale))
        self.handles.add(page)
        self.views[page] = (name, width, height, scale)
        if show:
            self.select(page)
        require(self.wait(page) == "about:blank", "wrong document")
        top, bottom = COLORS[name]
        script = f"""(() => {{
          document.documentElement.style.background = '#{top}';
          document.body.style.cssText = 'margin:0;position:fixed;inset:50% 0 0;background:#{bottom}';
          window.taps = [];
          window.addEventListener('click', e => taps.push([e.clientX, e.clientY]));
          window.wheels = [];
          window.paneScroll = document.createElement('div');
          paneScroll.style.cssText = 'position:fixed;left:16px;top:16px;width:90px;height:80px;overflow:auto';
          const content = document.createElement('div');
          content.style.height = '1600px';
          paneScroll.appendChild(content);
          document.body.appendChild(paneScroll);
          paneScroll.addEventListener('wheel', e => wheels.push([e.clientX, e.clientY]));
          window.jobs = 0;
          setInterval(() => {{ if (document.hidden) ++jobs; }}, 60);
          return JSON.stringify(true);
        }})()"""
        require(self.evaluate(page, script) is True, "script initialization")
        self.geometry(page)
        return page

    def select(self, page):
        if self.focus and self.focus != page:
            self.must(self.lib.odin_display(self.focus, True, False))
        self.must(self.lib.odin_display(page, True, True))
        self.focus = page
        self.shown.add(page)

    def hide(self, page):
        self.must(self.lib.odin_display(page, False, False))
        self.shown.discard(page)
        self.frames.pop(page, None)
        if self.focus == page:
            self.focus = None
        self.sample(page)

    def close(self, page):
        self.shown.discard(page)
        self.frames.pop(page, None)
        self.views.pop(page, None)
        if self.focus == page:
            self.focus = None
        super().close(page)

    def resize(self, page, width, height, scale):
        self.must(self.lib.odin_resize(page, width, height, scale))
        self.views[page] = (self.views[page][0], width, height, scale)
        self.frames.pop(page, None)

    def geometry(self, page):
        name, width, height, scale = self.views[page]
        expected = [width / scale, height / scale, scale, "visible" if page in self.shown else "hidden"]
        self.expect(page, lambda actual: actual == expected, f"{name} expected {expected}", STATE)

    def sample(self, page):
        frame = Frame()
        if not self.lib.odin_frame(page, c.byref(frame)):
            return False
        name, width, height, _ = self.views[page]
        try:
            require(page in self.shown, f"{name} received a hidden frame")
            require((frame.width, frame.height) == (width, height),
                    f"{name} got {frame.width}x{frame.height}, expected {width}x{height}")
            require(frame.bytes, f"{name} missing pixels")
            samples = tuple(c.string_at(frame.bytes + 4 * (width * y + x), 4)
                            for y in (3, height // 4, height * 3 // 4, height - 4)
                            for x in (3, width // 2, width - 4))
            for other, pair in PIXELS.items():
                if other != name:
                    require(not set(samples).intersection(pair), f"{name} leaked {other} pixels: {samples!r}")
            self.frames[page] = samples
            return True
        finally:
            self.lib.odin_free_pixels(frame.bytes, 4 * frame.width * frame.height)

    def tick(self):
        self.must(self.lib.odin_pump(self.raw))
        for page in list(self.views):
            self.sample(page)

    def correct(self, page):
        top, bottom = PIXELS[self.views[page][0]]
        return self.frames.get(page) == (top,) * 6 + (bottom,) * 6

    def painted(self, *pages):
        end = time.monotonic() + 12
        while not all(self.correct(page) for page in pages):
            require(time.monotonic() < end,
                    f"missing or incorrect pixels {[(self.views[p], self.frames.get(p)) for p in pages]!r}")
            self.tick()
            time.sleep(0.005)

    def tap(self, page, point, expected):
        self.select(page)
        for action in (1, 2, 3):
            self.must(self.lib.odin_pointer(page, action, *point, 0, 0, 0, 0))
        self.expect(page, lambda taps: taps == expected, "click coordinates", "JSON.stringify(taps)")

    def scroll(self, page, point, delta):
        self.select(page)
        self.must(self.lib.odin_pointer(page, 1, *point, 0, 0, 0, 0))
        self.must(self.lib.odin_pointer(page, 5, *point, 0, 0, delta, 0))
        expected = [delta, [point]]
        self.expect(page, lambda state: state == expected, f"wheel expected {expected}", SCROLL)
        return expected


def run(probe):
    a = probe.new("a", 640, 360, 2, True)
    probe.painted(a)
    b = probe.new("b", 414, 278, 1, True)
    probe.painted(a, b)
    c_page = probe.new("c", 510, 302, 2, False)
    for page in (a, b, c_page):
        probe.geometry(page)
    probe.tap(a, [55, 125], [[55, 125]])
    probe.tap(b, [330, 184], [[330, 184]])
    require(probe.evaluate(a, "JSON.stringify(taps)") == [[55, 125]], "cross-pane input")
    a_scroll = probe.scroll(a, [48, 52], 100)
    require(probe.evaluate(b, SCROLL) == [0, []], "first wheel crossed panes")
    b_scroll = probe.scroll(b, [63, 65], 140)
    require(probe.evaluate(a, SCROLL) == a_scroll, "second wheel crossed panes")
    probe.resize(a, 640, 360, 1)
    for page in (a, b, c_page):
        probe.geometry(page)
    probe.painted(a, b)
    probe.resize(a, 526, 354, 1)
    probe.resize(c_page, 600, 388, 2)
    for page in (b, c_page, a):
        probe.geometry(page)
    probe.painted(a, b)
    probe.hide(a)
    probe.geometry(a)
    probe.resize(b, 840, 618, 2)
    probe.geometry(b)
    probe.geometry(a)
    probe.painted(b)
    require(probe.evaluate(a, SCROLL) == a_scroll, "hidden resize altered the other pane")
    require(probe.evaluate(b, SCROLL) == b_scroll, "resizing lost scroll state")
    before = probe.evaluate(a, "JSON.stringify(jobs)")
    probe.expect(a, lambda jobs: jobs > before, "hidden timer", "JSON.stringify(jobs)")
    probe.select(c_page)
    probe.geometry(c_page)
    probe.painted(b, c_page)
    probe.hide(b)
    probe.hide(c_page)
    for page in (a, b, c_page, b, a):
        probe.select(page)
        require(probe.sample(page) and probe.correct(page), f"wrong first frame for {probe.views[page]}")
        probe.geometry(page)
        probe.hide(page)
    probe.select(b)
    probe.select(a)
    probe.painted(a, b)
    require(probe.evaluate(a, SCROLL) == a_scroll, "first pane lost scroll on return")
    require(probe.evaluate(b, SCROLL) == b_scroll, "second pane lost scroll on return")
    probe.close(a)
    probe.geometry(b)
    probe.tap(b, [110, 208], [[330, 184], [110, 208]])
    probe.resize(b, 600, 388, 2)
    probe.select(c_page)
    probe.painted(b, c_page)
    for hidden, remaining in ((b, c_page), (c_page, b)):
        probe.hide(hidden)
        probe.resize(remaining, 600, 388, 2)
        probe.painted(remaining)
        probe.select(hidden)
        require(probe.sample(hidden) and probe.correct(hidden), "stale pixels after equal-size switch")
        probe.geometry(remaining)
    probe.close(c_page)
    probe.resize(b, 324, 204, 1)
    probe.painted(b)
    probe.geometry(b)
    probe.close(b)
    again = probe.new("c", 358, 222, 1, True)
    probe.painted(again)
    probe.close(again)


if __name__ == "__main__":
    runtime = Probe(sys.argv[1])
    try:
        run(runtime)
    finally:
        runtime.stop()
    print("PASS independent pixels, clicks, scrolling, resize, scale, visibility, background work, switches and reopen")
