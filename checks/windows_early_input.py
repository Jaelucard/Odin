import argparse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import threading
import time

from bench.platform import exclusive
from bench.protocol import require
from checks.windows_ui import isolated_workspace, until


HTML = b"""<!doctype html><meta charset="utf-8"><title>Waiting for frame</title>
<textarea style="width:95vw;height:85vh" autofocus></textarea>
<iframe hidden src="/child"></iframe>
<script>
const field = document.querySelector('textarea');
const report = name => fetch('/' + name);
const interactive = () => document.readyState === 'interactive' && document.activeElement === field;
document.addEventListener('DOMContentLoaded', () => {
  field.focus();
  requestAnimationFrame(() => requestAnimationFrame(() => {
    if (interactive()) report('painted');
  }));
});
field.addEventListener('click', () => {
  if (!interactive()) return;
  let count = 0;
  const update = () => {
    if (!interactive()) return;
    history.replaceState(++count, '', location.href);
    if (count === 3) report('click');
    if (count < 60) requestAnimationFrame(update);
  };
  update();
});
field.addEventListener('input', () => {
  if (interactive() && field.value === 'od') report('prefix');
  if (document.readyState === 'complete' && field.value === 'odin') report('word');
});
window.addEventListener('load', () => {
  document.title = field.value === 'od' ? 'Prefix retained' : 'Missing prefix';
});
</script>"""


@contextmanager
def delayed_frame():
    release = threading.Event()
    markers = {key: threading.Event() for key in ('child', 'painted', 'click', 'prefix', 'word')}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            if self.headers.get('Host') != authority:
                return self.send_error(400)
            if self.path == '/':
                data = HTML
            elif self.path[1:] in markers:
                markers[self.path[1:]].set()
                if self.path == '/child':
                    release.wait(70)
                data = b'<!doctype html><title>OK</title>'
            else:
                return self.send_error(404)
            self.send_response(200)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(data)))
            self.send_header('Cache-Control', 'no-store')
            self.end_headers()
            self.wfile.write(data)

    with ThreadingHTTPServer(('127.0.0.1', 0), Handler) as server:
        authority = f'127.0.0.1:{server.server_port}'
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f'http://{authority}/', release, markers
        finally:
            release.set()
            server.shutdown()
            thread.join()


def exercise(binary, hold):
    with isolated_workspace(binary, 'early-input') as (ui, profile), delayed_frame() as site:
        origin, release, markers = site
        ui.enter(143, origin, 13)
        require(markers['child'].wait(12), 'child did not start loading')
        require(markers['painted'].wait(6), 'no focused interactive field before child completion')
        ui.wait_focus(0)
        time.sleep(hold)
        ui.menu_item(146, 2)
        ui.panel('Commands')
        ui.enter(158, 'Resources', 13)
        ui.panel('Resources')
        ui.has_result('Interactive')
        ui.click(152)
        ui.visible(150, False)
        ui.wait_focus(0)
        point = (390 << 16) | 310
        ui.post(0, 0x0201, 1, point)
        ui.post(0, 0x0202, 0, point)
        require(markers['click'].wait(4), 'click lost during load')
        for char in 'od':
            ui.post(0, 0x0102, ord(char), 1)
        require(markers['prefix'].wait(4), 'typed prefix lost during load')
        release.set()
        ui.wait_text(103, 'Prefix retained')
        ui.wait_focus(0)
        for char in 'in':
            ui.post(0, 0x0102, ord(char), 1)
        require(markers['word'].wait(4), 'expected the complete word odin')
        ui.post(0, 0x0010)
        until(ui.prompt, bool, 'discard edited page confirmation')
        ui.answer(6, 'discard synthetic draft')
        require(ui.process.wait(12) == 0, 'workspace shutdown failed')
        checkpoint = profile / 'recovery' / 'odin-74657374.json'
        pages = json.loads(checkpoint.read_text(encoding='utf-8'))['session']['pages']
        require(len(pages) == 1 and pages[0]['record']['url'] == origin
                and pages[0]['navigation'] != 'get', 'edited page became replayable')
        return {key: event.is_set() for key, event in markers.items()}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--odin', type=Path, required=True)
    parser.add_argument('--hold', type=float, default=0.5)
    args = parser.parse_args()
    require(0 <= args.hold <= 45, 'hold must be between 0 and 45 seconds')
    with exclusive():
        markers = exercise(args.odin.resolve(strict=True), args.hold)
        print(json.dumps({'passed': True, 'hold': args.hold, 'observed': markers}))


if __name__ == '__main__':
    main()
