import argparse
from contextlib import contextmanager
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import subprocess

from bench.platform import exclusive
from bench.protocol import require
from bench.temporary import owned_directory
from checks.native_ordinary import ordinary_site
from checks.windows_ui import Workspace, until


@contextmanager
def launch(binary, root):
    env = dict(os.environ, LOCALAPPDATA=root, USERPROFILE=root, TEMP=root, TMP=root, TMPDIR=root)
    with subprocess.Popen([binary, '--window', 'full', '--policy', 'off'], env=env) as process:
        try:
            ui = Workspace(process)
            ui.resize_drag(1280, 800)
            yield ui
            ui.close()
        finally:
            if process.poll() is None:
                process.kill()


def load(ui, url, checkpoint, new=False):
    if new:
        ui.click(137)
        ui.wait_text(143, '')
    ui.enter(143, url, 13)
    ui.wait_text(143, url)

    def saved():
        if not checkpoint.exists():
            return False
        pages = json.loads(checkpoint.read_text(encoding='utf-8'))['session']['pages']
        return any(row['navigation'] == 'get' and row['record']['url'] == url for row in pages)

    until(saved, bool, f'verified GET for {url}', seconds=15)


def settings(ui, change):
    ui.menu_item(146, 22)
    ui.panel('Settings')
    if change:
        require(ui.send(163, 0x0186, 4) == 4, 'cannot select provider setting')
        ui.menu_item(165, 1)
    ui.setting(4, 'Search provider    DuckDuckGo')
    ui.setting(5, 'Minimum tab width    140 px', change=change)
    ui.setting(6, 'Show addresses in split headings    On', change=change)
    ui.click(152)
    ui.visible(150, False)


def closed(ui, present, reopen=False):
    ui.menu_item(146, 2)
    ui.panel('Commands')
    ui.enter(158, 'Recently closed')
    ui.has_result('Search the web')
    ui.items(2 if present else 1)
    if present:
        ui.has_result('Recently closed / Survey journal')
    if reopen:
        require(ui.send(163, 0x0188) == 0, 'closed tab should precede web search')
    ui.click(165 if reopen else 152)
    ui.visible(150, False)


def left_width(ui):
    rect = wintypes.RECT()
    require(ui.user.GetClientRect(ui.handle(169), ctypes.byref(rect)), 'left pane unavailable')
    return rect.right


def exercise(binary, root, origin, requests):
    checkpoint = Path(root) / 'Odin' / 'TestShell' / 'test' / 'recovery' / 'odin-74657374.json'
    one, two, left, right, journal = [origin + '/page/' + key for key in ('t01', 't04', 't19', 't24', 't03')]
    with launch(binary, root) as ui:
        for index, url in enumerate((one, two)):
            load(ui, url, checkpoint, new=bool(index))
            ui.menu_item(146, 14)
            ui.panel('Edit')
            ui.enter(158, 'Study', 13)
            ui.visible(150, False)
            until(lambda: ui.text(103 + index), lambda title: 'Study /' in title, 'group membership')
        ui.menu_item(146, 15)
        ui.visible(104, False)
        ui.menu_item(101, 1)
        ui.panel('Edit')
        ui.enter(158, 'Research', 13)
        ui.wait_text(101, 'Research')
        load(ui, left, checkpoint)
        load(ui, right, checkpoint, new=True)
        load(ui, journal, checkpoint, new=True)
        ui.click(135)
        ui.wait_text(143, right)
        closed(ui, True)
        settings(ui, True)
        ui.click(103)
        ui.wait_text(143, left)
        ui.menu_item(145)
        ui.wait_text(169, left)
        ui.wait_text(170, right)
        ui.drag_divider()
        width = left_width(ui)
        ui.click(170)
        ui.wait_text(143, right)

    saved = json.loads(checkpoint.read_text(encoding='utf-8'))
    layout = saved['workspace']
    require([p['name'] for p in layout['projects']] == ['Workspace', 'Research'], 'lost workspace names')
    require(layout['active'] == 1, 'wrong active workspace')
    study, research = (project['space'] for project in layout['projects'])
    require(study['folded'] == ['Study'] and [t['group'] for t in study['tabs']] == ['Study', 'Study'],
            'group structure not saved')
    urls = {p['record']['key']['tab']: p['record']['url'] for p in saved['session']['pages']}
    require(len(urls) == 4 and [urls[t['active']] for t in study['tabs']] == [one, two], 'wrong page order')
    pair, = research['tabs']
    require([urls[key] for key in pair['pages']] == [left, right] and urls[pair['active']] == right
            and pair['ratio'] > 0.5, 'invalid saved split')
    before = requests()
    with launch(binary, root) as ui:
        ui.wait_text(101, 'Research')
        ui.wait_text(143, right)
        ui.wait_text(169, left)
        ui.wait_text(170, right)
        until(lambda: left_width(ui), lambda current: abs(current - width) <= 2, 'restored split width')
        settings(ui, False)
        closed(ui, False)
        ui.click(169)
        ui.wait_text(143, left)
        ui.click(170)
        ui.wait_text(143, right)
        until(requests, lambda counts: all(counts.get(k) == before[k] + 1 for k in
              ('GET /page/t19', 'GET /page/t24')), 'both visible panes loaded', seconds=12)
        require(all(requests()[k] == before[k] for k in ('GET /page/t01', 'GET /page/t04', 'GET /page/t03')),
                'startup woke an inactive project or closed page')
        ui.menu_item(101, 0)
        ui.wait_text(101, 'Workspace')
        ui.wait_text(143, two)
        ui.visible(104, False)
        ui.click(103)
        ui.visible(104)
        for index, key in enumerate(('t01', 't04')):
            until(lambda: ui.text(103 + index), lambda text: 'Study /' in text and key in text, 'restored group')
        load(ui, journal, checkpoint, new=True)
        ui.click(135)
        ui.wait_text(143, two)
        closed(ui, True, reopen=True)
        ui.wait_text(143, journal)
        ui.wait_text(105, 'Survey journal | t03', 12)
        until(requests, lambda counts: counts.get('GET /page/t03') == before['GET /page/t03'] + 2,
              'one setup and one reopen')
        closed(ui, False)
        ui.menu_item(146, 22)
        ui.panel('Settings')
        ui.setting(1, 'Remember history this session    Off', change=True)
        ui.click(152)
        ui.visible(150, False)
        ui.click(135)
        ui.wait_text(143, two)
        closed(ui, False)
    return {'passed': True, 'projects': 2, 'split_ratio': pair['ratio'], 'requests': requests()}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--odin', type=Path, required=True)
    args = parser.parse_args()
    with exclusive(), owned_directory(prefix='odin-workspace-resume-') as root, ordinary_site() as site:
        print(json.dumps(exercise(args.odin.resolve(strict=True), root, *site)))


if __name__ == '__main__':
    main()
