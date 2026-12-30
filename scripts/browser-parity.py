#!/usr/bin/env python3
"""Capture the current production preview session, or compare immutable PNGs.

No navigation, fixture mutation, resizing, reference promotion or visual verdict.
Use agent-browser interactively first; capture requires a visible readiness marker.
"""
import argparse
from datetime import datetime, timezone
import hashlib
import html
import struct
import json
import re
import shutil
import subprocess
import time
from pathlib import Path
from urllib.parse import parse_qs, urlparse

def png_dimensions(path: Path) -> tuple[int, int]:
    with path.open("rb") as image:
        header = image.read(24)
    if header[:8] != b"\x89PNG\r\n\x1a\n" or header[12:16] != b"IHDR":
        raise ValueError(f"Not a PNG: {path}")
    return struct.unpack(">II", header[16:24])


def require_fields(record: dict, fields: tuple, label: str) -> None:
    for field in fields:
        if field not in record:
            raise ValueError(f"{label}: missing {field}")

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def validate_capture(state, scenario):
    url = urlparse(state['url'])
    if url.hostname not in ('127.0.0.1', 'localhost', '::1') or url.path != '/preview.html' or parse_qs(url.query).get('scenario') != [scenario]:
        raise ValueError('Open the loopback production preview with the exact requested scenario first')
    if state['device_scale'] != 1 or state['text_scale'] != 1:
        raise ValueError('Set device and interface/text scale to 1 before baseline capture')


def capture(session, scenario, ready, output):
    if not shutil.which('agent-browser'):
        raise ValueError('Missing agent-browser. Stop and request authorized setup; no automatic install or native fallback.')
    if output.exists():
        raise ValueError('Capture output already exists; use a new evidence directory')
    started = time.monotonic()

    def browser(*args):
        result = subprocess.run(['agent-browser', '--session', session, '--json', *args], capture_output=True, text=True, timeout=40)
        if result.returncode:
            raise ValueError(f'agent-browser {args[0]} failed: {result.stderr or result.stdout}')
        response = json.loads(result.stdout)
        if not response.get('success'):
            raise ValueError(f'Browser command failed: {response}')
        return response['data']

    browser('wait', '--fn', f'document.body.innerText.includes({json.dumps(ready)})')
    browser('wait', '--fn', "document.querySelector('#preview-surface') && document.fonts.status === 'loaded' && [...document.images].every(i => i.complete && i.naturalWidth > 0)")
    state = browser('eval', '''(() => ({url: location.href, viewport: [innerWidth, innerHeight],
      device_scale: devicePixelRatio, text_scale: Number(getComputedStyle(document.documentElement).getPropertyValue('--interface-scale').trim() || 1),
      renderer: navigator.userAgent, focus: {tag: document.activeElement.tagName, label: document.activeElement.getAttribute('aria-label'), text: document.activeElement.textContent.slice(0,120)},
      scroll: [...document.querySelectorAll('*')].filter(e => e.scrollTop || e.scrollLeft).map(e => ({tag:e.tagName, id:e.id, class:e.className, x:e.scrollLeft,y:e.scrollTop})),
      page_scroll: [scrollX,scrollY], fonts: document.fonts.status, assets: [...document.images].map(i=>({src:i.currentSrc, complete:i.complete, width:i.naturalWidth})),
      surface: document.querySelector('#preview-surface').getBoundingClientRect().toJSON()}))()''')['result']
    validate_capture(state, scenario)
    surface = state['surface']
    if surface['x'] != 0 or surface['y'] != 0 or surface['width'] < state['viewport'][0] or surface['height'] < state['viewport'][1]:
        raise ValueError('Production surface does not cover the viewport; reset page scroll before capture')
    root = Path(__file__).resolve().parents[1]

    def git(*args):
        return subprocess.check_output(['git', '-C', str(root), *args])

    files = git('ls-files', '-co', '--exclude-standard', '-z').decode().split('\0')
    sources = {name: sha(root / name) for name in files if name and (root / name).is_file()}
    output.mkdir(parents=True)
    (output / 'source-files.json').write_text(json.dumps(sources, indent=2) + '\n')
    (output / 'source.patch').write_bytes(git('diff', '--binary', 'HEAD'))
    (output / 'source-status.txt').write_bytes(git('status', '--porcelain'))
    state.update(revision=git('rev-parse', 'HEAD').decode().strip(), scenario=scenario, session=session,
                 readiness_marker=ready, source_manifest_sha256=sha(output / 'source-files.json'))
    (output / 'snapshot.json').write_text(json.dumps(browser('snapshot'), indent=2) + '\n')
    browser('screenshot', str((output / 'candidate.png').resolve()))
    if png_dimensions(output / 'candidate.png') != tuple(state['viewport']):
        raise ValueError('Screenshot dimensions differ from logical viewport; capture is invalid')
    state.update(captured_at=datetime.now(timezone.utc).isoformat(),
                 capture_seconds=round(time.monotonic() - started, 3), image_sha256=sha(output / 'candidate.png'),
                 inspection='not inspected', approval='not requested')
    (output / 'capture.json').write_text(json.dumps(state, indent=2) + '\n')
    print(output / 'capture.json')


def compare(reference, candidate, metadata, output):
    if output.exists():
        raise ValueError('Report output already exists; preserve earlier evidence')
    for kind, image in (('reference', reference), ('candidate', candidate)):
        identity = metadata[kind]
        require_fields(identity, ('viewport', 'device_scale', 'text_scale'), kind)
        if identity['device_scale'] != 1 or identity['text_scale'] != 1 or tuple(identity['viewport']) != png_dimensions(image):
            raise ValueError(f'{kind}: dimensions/scales do not match PNG; never stretch')
    if metadata['reference']['viewport'] != metadata['candidate']['viewport']:
        raise ValueError('Reference/candidate dimensions must match; never stretch')
    require_fields(metadata['reference'], ('identity', 'state'), 'reference')
    captured = metadata['candidate']
    require_fields(captured, ('revision', 'scenario', 'url', 'renderer', 'focus', 'scroll',
                                   'page_scroll', 'fonts', 'assets', 'readiness_marker',
                                   'source_manifest_sha256', 'image_sha256'), 'candidate')
    validate_capture(captured, captured['scenario'])
    if not captured['renderer'] or not captured['readiness_marker'] or captured['fonts'] != 'loaded':
        raise ValueError('candidate: require renderer, readiness_marker and loaded fonts')
    if not isinstance(captured['focus'], dict) or not captured['focus'].get('tag'):
        raise ValueError('candidate: require captured focus tag')
    if not all(isinstance(captured[key], list) for key in ('scroll', 'page_scroll', 'assets')) or len(captured['page_scroll']) != 2:
        raise ValueError('candidate: require captured scroll, page_scroll and assets lists')
    if not re.fullmatch(r'[0-9a-f]{64}', str(captured['source_manifest_sha256'])):
        raise ValueError('candidate: require source_manifest_sha256 local-change identity')
    if captured['image_sha256'] != sha(candidate):
        raise ValueError('candidate: image_sha256 does not match supplied PNG; use its actual capture.json')
    if not re.fullmatch(r'[0-9a-f]{40}', str(metadata['candidate']['revision'])):
        raise ValueError('candidate: require exact source revision')
    if not all(metadata['reference'][key] for key in ('identity', 'state')) or not metadata['candidate']['scenario']:
        raise ValueError('Declare reference identity/state and candidate scenario')
    require_fields(metadata, ('inspection', 'differences', 'approval'), 'comparison')
    if any(not metadata[key] for key in ('inspection', 'differences', 'approval')):
        raise ValueError('Declare inspection, differences and approval separately')
    output.mkdir(parents=True)
    manifest = {'metadata': metadata, 'images': {}}
    for kind, source in (('reference', reference), ('candidate', candidate)):
        shutil.copyfile(source, output / f'{kind}.png')
        manifest['images'][kind] = {'sha256': sha(source), 'source': str(source.resolve())}
    (output / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
    (output / 'index.html').write_text('''<!doctype html><html lang="en"><meta charset="utf-8"><title>Browser comparison</title>
<style>body{background:#17181c;color:#eee;font:14px system-ui}#pair{display:flex;gap:16px;overflow:auto}img{display:block;max-width:none}#blend{position:relative;width:max-content}#blend img+img{position:absolute;inset:0;opacity:.5}#blend.diff img+img{mix-blend-mode:difference;opacity:1}pre{white-space:pre-wrap}</style>
<h1>Browser reference / candidate — inspection aid, not approval</h1>
<p>Original pixels, no stretching. Scroll horizontally for side-by-side. Browser evidence is not native Tauri/WebKit qualification.</p>
<button onclick="document.querySelector('#blend').classList.toggle('diff')">Toggle overlay / difference</button>
<div id="pair"><figure><figcaption>Approved reference</figcaption><img src="reference.png" alt="Reference"></figure><figure><figcaption>Candidate (not approved)</figcaption><img src="candidate.png" alt="Candidate"></figure></div>
<div id="blend"><img src="reference.png" alt="Reference underneath"><img src="candidate.png" alt="Candidate overlay"></div><pre>''' + html.escape(json.dumps(manifest, indent=2)) + '</pre></html>')
    print(output / 'index.html')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    cap = commands.add_parser('capture')
    for name in ('session', 'scenario', 'ready'):
        cap.add_argument('--' + name, required=True)
    cap.add_argument('--output', type=Path, required=True)
    report = commands.add_parser('compare')
    for name in ('reference', 'candidate', 'metadata', 'output'):
        report.add_argument('--' + name, type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.command == 'capture':
            capture(args.session, args.scenario, args.ready, args.output)
        else:
            compare(args.reference, args.candidate, json.loads(args.metadata.read_text()), args.output)
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
        parser.exit(1, f'Browser evidence failed: {error}\n')
