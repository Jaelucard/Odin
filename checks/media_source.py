import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import time

from bench.platform import exclusive
from bench.temporary import owned_directory
from .servo_api import engine, require


def tracks(root):
    pipelines = {
        'video/mp4; codecs="avc1.42C01E"': (
            'videotestsrc pattern=ball num-buffers=96 ! video/x-raw,format=I420,width=160,height=96,framerate=15/1 '
            '! x264enc tune=zerolatency speed-preset=ultrafast threads=1 key-int-max=15 pass=quant quantizer=32 '
            '! video/x-h264,profile=constrained-baseline,level=(string)3 ! h264parse'),
        'audio/mp4; codecs="mp4a.40.2"': (
            'audiotestsrc wave=silence samplesperbuffer=1024 num-buffers=300 '
            '! audio/x-raw,format=F32LE,rate=48000,channels=1 ! avenc_aac bitrate=32000 ! aacparse'),
    }
    result = {}
    for mime, pipeline in pipelines.items():
        name = mime.split('/')[0] + '.mp4'
        args = f'{pipeline} ! mp4mux fragment-duration=1000 ! filesink location={name}'
        subprocess.run(['gst-launch-1.0.exe', '-q', *args.split()], cwd=root, check=True, timeout=30)
        data = (root / name).read_bytes()
        require(len(data) < 256_000 and b'moov' in data and data.count(b'moof') > 1, f'invalid fixture {name}')
        result[mime] = base64.b64encode(data).decode('ascii')
    return result


START = """JSON.stringify((tracks => {
  const check = (ok, label) => { if (!ok) throw Error(label) }
  const throws = (name, fn) => {
    try { fn() } catch (e) { if (e.name === name) return; throw e }
    throw Error('expected ' + name)
  }
  const source = new MediaSource()
  const video = document.body.appendChild(document.createElement('video'))
  video.muted = true
  const url = URL.createObjectURL(source)
  const events = []
  const lists = []
  let error = ''
  let seeked = false
  let first
  let updates = 0
  const fail = e => { error = String(e) }
  check(source.readyState === 'closed' && source.sourceBuffers.length === 0, 'initial state')
  throws('InvalidStateError', () => source.endOfStream())
  check(!MediaSource.isTypeSupported('video/unknown'), 'unsupported mime')
  video.onerror = () => fail('media error ' + video.error.code)
  source.onsourceopen = () => events.push('open')
  source.onsourceended = () => events.push('ended')
  source.onsourceclose = () => events.push('closed')
  window.readMedia = () => ({
    state:source.readyState, buffers:source.sourceBuffers.length, events, lists, error,
    duration:source.duration, mediaDuration:video.duration, active:source.activeSourceBuffers.length,
    width:video.videoWidth, height:video.videoHeight, paused:video.paused, time:video.currentTime,
    seeked, ended:video.ended, updates
  })
  video.onseeked = () => { seeked = true }
  window.prepareMedia = () => {
    URL.revokeObjectURL(url)
    throws('NotSupportedError', () => source.addSourceBuffer('video/unknown'))
    const empty = source.addSourceBuffer(Object.keys(tracks)[0])
    source.removeSourceBuffer(empty)
    check(source.sourceBuffers.length === 0, 'empty buffer was not removed')
    throws('InvalidStateError', () => empty.buffered)
    throws('NotFoundError', () => source.removeSourceBuffer(empty))
    source.duration = 120
    check(source.duration === 120, 'explicit duration')
    first = source.addSourceBuffer(Object.keys(tracks)[0])
    first.onerror = () => fail('preparing first track')
    first.onupdateend = () => updates++
    first.remove(8, 9)
    return readMedia()
  }
  window.partialMedia = () => {
    const bytes = Uint8Array.from(atob(Object.values(tracks)[0]), c => c.charCodeAt(0))
    first.appendBuffer(bytes.subarray(0, 19))
    return readMedia()
  }
  window.appendMedia = () => {
    first.abort()
    first.onupdateend = null
    for (const [mime, base64] of Object.entries(tracks)) {
      check(MediaSource.isTypeSupported(mime), mime)
      const buffer = lists.length ? source.addSourceBuffer(mime) : first
      const log = []
      lists.push(log)
      check(source.sourceBuffers[lists.length - 1] === buffer && !buffer.updating, 'new buffer')
      for (const event of ['updatestart', 'update', 'abort', 'updateend']) {
        buffer.addEventListener(event, () => log.push(event))
      }
      buffer.onerror = () => fail(mime)
      const bytes = Uint8Array.from(atob(base64), c => c.charCodeAt(0))
      const padded = new Uint8Array(bytes.length + 8)
      padded.set(bytes, 4)
      if (lists.length === 1) {
        buffer.appendBuffer(bytes)
        buffer.abort()
        check(!buffer.updating, 'cancel before processing')
      }
      buffer.appendBuffer(lists.length === 1 ? bytes.buffer : padded.subarray(4, -4))
      bytes.fill(0)
      padded.fill(0)
      check(buffer.updating, 'append must start asynchronously')
      throws('InvalidStateError', () => buffer.appendBuffer(bytes))
      throws('InvalidStateError', () => source.endOfStream())
    }
    return readMedia()
  }
  window.playMedia = () => {
    for (let i = 0; i < 2; i++) {
      const buffer = source.sourceBuffers[i]
      const ranges = buffer.buffered
      check(!buffer.updating && ranges.length && ranges.end(ranges.length - 1) > 5, 'missing track ' + i)
    }
    source.endOfStream()
    video.play().catch(fail)
    return readMedia()
  }
  window.repeatPlay = () => { video.play().catch(fail); return readMedia() }
  window.pauseMedia = () => { video.pause(); return readMedia() }
  window.seekMedia = () => { video.currentTime = 4; return readMedia() }
  window.closeMedia = () => {
    video.removeAttribute('src')
    video.load()
    const peer = document.createElement('video')
    peer.onerror = () => events.push('revoked')
    peer.onloadedmetadata = () => fail('revoked URL reused')
    peer.src = url
    document.body.appendChild(peer)
    return readMedia()
  }
  video.src = url
  return readMedia()
})(TRACKS))"""
READ = "JSON.stringify(readMedia())"


def check(runtime, media):
    page, _ = runtime.open("about:blank")

    def wait(label, valid):
        def accept(state):
            require(not state['error'], f"{label}: {state}")
            return valid(state)
        return runtime.expect(page, accept, label, READ)

    require(runtime.evaluate(page, "JSON.stringify(typeof MediaSource === 'function')"), 'missing MediaSource')
    runtime.evaluate(page, START.replace('TRACKS', json.dumps(media)))
    wait('sourceopen', lambda s: s['state'] == 'open' and s['events'] == ['open'])
    for count, action in enumerate(('prepareMedia', 'partialMedia'), 1):
        runtime.evaluate(page, f'JSON.stringify({action}())')
        before = wait(action, lambda s: s['updates'] == count)
        require(before['active'] == 0, f"an empty track became active: {before}")
    runtime.evaluate(page, 'JSON.stringify(appendMedia())')
    updates = ['updatestart', 'update', 'updateend']
    canceled = ['updatestart', 'abort', 'updateend']
    wait('append', lambda s: s['buffers'] == 2 and s['lists'] == [canceled + updates, updates])
    runtime.evaluate(page, 'JSON.stringify(playMedia())')
    playing = wait('playback', lambda s: s['state'] == 'ended' and s['events'] == ['open', 'ended']
                   and [s['width'], s['height']] == [160, 96] and not s['paused'] and s['time'] > .4)
    require(playing['active'] == 2 and all(6 <= (playing[key] or 0) < 7 for key in ('duration', 'mediaDuration')),
            f"duration should end at the last media sample: {playing}")
    again = runtime.evaluate(page, 'JSON.stringify(repeatPlay())')
    wait('repeat play', lambda s: not s['paused'] and s['time'] > again['time'] + 1.25)
    stopped = runtime.evaluate(page, 'JSON.stringify(pauseMedia())')
    require(stopped['paused'] and stopped['time'] >= playing['time'], f"pause failed: {stopped}")
    start = time.monotonic()
    settled = wait('pause', lambda s: s['paused'] and time.monotonic() - start > .4)
    held = wait('hold', lambda s: s['paused'] and time.monotonic() - start > 1.4)
    require(abs(held['time'] - settled['time']) < .02, f"playback continued while paused: {held}")
    runtime.evaluate(page, 'JSON.stringify(seekMedia())')
    seek = wait('seek', lambda s: s['paused'] and s['seeked'] and abs(s['time'] - 4) < .1)
    runtime.evaluate(page, 'JSON.stringify(repeatPlay())')
    progress = wait('playback after seek', lambda s: not s['paused'] and not s['ended'] and 4.4 < s['time'] < 6.4)
    ended = wait('end of playback', lambda s: s['ended'] and s['paused'])
    require(abs(ended['time'] - playing['duration']) < .1, f"playback ended early: {ended}")
    runtime.evaluate(page, 'JSON.stringify(closeMedia())')
    closed = wait('detach', lambda s: s['state'] == 'closed' and s['buffers'] == 0 and
                  sorted(s['events']) == ['closed', 'ended', 'open', 'revoked'])
    runtime.close(page)
    return dict(playback=playing, paused=held['time'], seek=seek['time'], resumed=progress['time'],
                ended=ended['time'], closed=closed['events'])


def worker(path, root):
    media = tracks(Path(root))
    with engine(Path(path)) as runtime:
        print(json.dumps(check(runtime, media)))


if __name__ == "__main__":
    with exclusive(), owned_directory(prefix='odin-mse-') as root:
        env = dict(os.environ, HOME=root, USERPROFILE=root, LOCALAPPDATA=root, APPDATA=root,
                   TMP=root, TEMP=root, TMPDIR=root, GST_REGISTRY_1_0=os.path.join(root, 'gst.db'))
        cmd = [sys.executable, '-B', '-c', 'import sys;from checks.media_source import worker;worker(*sys.argv[1:])',
               str(Path(sys.argv[1]).resolve(strict=True)), root]
        subprocess.run(cmd, env=env, check=True, timeout=90)
