#!/usr/bin/env python3
"""Record a checkout fix from a disposable 80x22 Shellboy terminal."""
import argparse
from contextlib import contextmanager, suppress
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from functools import lru_cache
import os
from pathlib import Path
import re
import select
import shlex
import shutil
import subprocess
from tempfile import TemporaryDirectory
from threading import Event, Thread
from time import monotonic

import pty_capture
from vt_screen import indexed_color

ROOT = Path(__file__).resolve().parents[2]
MAX_BYTES = 2_000_000
PROJECT = Path('/private/tmp/s')
BACKGROUND = '14191f'
FOREGROUND = 'e1e6eb'
CAPTION_BG = '243447'
# VS Code Dark+ terminal ANSI colors, in SGR index order.
ANSI_DARK = ('000000', 'cd3131', '0dbc79', 'e5e510', '2472c8', 'bc3fbc', '11a8cd', 'e5e5e5',
             '666666', 'f14c4c', '23d18b', 'f5f543', '3b8eea', 'd670d6', '29b8db', 'e5e5e5')
ANSI_NAMES = ('Black', 'Red', 'Green', 'Yellow', 'Blue', 'Magenta', 'Cyan', 'White')


def dark_index(index):
    return ANSI_DARK[index] if 0 <= index < len(ANSI_DARK) else indexed_color(index)


def channels(color):
    return tuple(bytes.fromhex(color))


@lru_cache(maxsize=512)
def luminance(color):
    def linear(channel):
        value = channel / 255
        return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4

    return sum(weight * linear(value) for weight, value in zip((.2126, .7152, .0722), channels(color)))


def contrast(foreground, background):
    low, high = sorted((luminance(foreground), luminance(background)))
    return (high + .05) / (low + .05)


@lru_cache(maxsize=512)
def readable(foreground, background):
    # Leave a margin for GIF palette reduction. Against middle gray neither
    # endpoint may reach the margin, but one always reaches WCAG's 4.5:1.
    endpoints = ('000000', 'ffffff')
    target_color = max(endpoints, key=lambda color: contrast(color, background))
    target = min(4.7, contrast(target_color, background))
    if contrast(foreground, background) >= target:
        return foreground
    start, end = channels(foreground), channels(target_color)
    for step in range(1, 256):
        color = bytes((a * (255-step) + b * step + 127) // 255 for a, b in zip(start, end)).hex()
        if contrast(color, background) >= target:
            return color
    raise ValueError('No readable foreground')


@contextmanager
def disposable_project():
    try:
        PROJECT.mkdir(mode=0o700)
    except FileExistsError:
        raise SystemExit(f'{PROJECT} already exists; refusing to touch it.') from None
    identity = PROJECT.lstat()
    try:
        yield PROJECT
    finally:
        if not os.path.samestat(identity, PROJECT.lstat()):
            raise RuntimeError(f'{PROJECT} was replaced; refusing to remove it.')
        shutil.rmtree(PROJECT)

QUESTION = 'The checkout test fails. Find out why and fix it.'
CHILD = 'Why is checkout charging too much?'
CAUSE = 'Checkout adds the shipping fee twice.'
HUMAN = 'Charge shipping per order or per item?'
ANSWER = 'Per order.'
FIX = 'sed -i "" "s/+ shipping + shipping/+ shipping/" checkout.py'
TEST = 'python3 check_shipping.py 2>&1'
DONE = 'Fixed: shipping is charged once per order.'


class Terminal(pty_capture.Terminal):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.screen.indexed_color = dark_index
        original = self.screen.csi
        self.cursor_reports = []

        def csi(sequence):
            if sequence in ('6n', '?6n'):
                row = self.screen.y + 1
                column = min(self.screen.x + 1, self.screen.columns)
                self.cursor_reports.append((row, column))
                self.send(f'\x1b[{"?" if sequence.startswith("?") else ""}{row};{column}R')
            else:
                original(sequence)

        self.screen.csi = csi

    def finish(self):
        deadline = monotonic() + pty_capture.WATCHDOG_SECONDS
        while self.process.poll() is None:
            if monotonic() >= deadline:
                raise TimeoutError(f'PTY did not close:\n{self.cells()}')
            if select.select([self.master], [], [], .05)[0]:
                self.read_ready(render=False)
        if self.process.returncode:
            raise RuntimeError(f'PTY exited {self.process.returncode}')
        self.close(force=True)

    def prompt(self, text, *, fresh=False):
        deadline = monotonic() + pty_capture.WATCHDOG_SECONDS
        while not (self.screen.normal is None and any(
            row.rstrip().endswith(text) for row in self.cells().splitlines()
        ) and (not fresh or self.cells().count(f'{PROJECT} $') >= 2)):
            if monotonic() >= deadline:
                raise TimeoutError(f"Expected shell prompt {text!r}\n{self.cells()}")
            if select.select([self.master], [], [], .05)[0]:
                self.read_ready()
                self.screen.feed(self.frames.decoder.decode(self.frames.pending))
                self.frames.pending.clear()


def model():
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            if self.path != '/v1/models':
                self.send_error(404)
                return
            self.respond({'object': 'list', 'data': [{'id': 'example', 'object': 'model'}]})

        def tool(self, name, command):
            self.complete(name, {'type': 'function_call', 'call_id': name, 'name': 'shell',
                                 'arguments': json.dumps({'command': command})})

        def say(self, text):
            self.complete('message', {'type': 'message', 'role': 'assistant',
                                      'content': [{'type': 'output_text', 'text': text}]})

        def complete(self, name, item):
            self.respond({'type': 'response.completed', 'response': {
                'id': 'demo-' + name, 'status': 'completed', 'output': [item]}}, stream=True)

        def respond(self, body, stream=False):
            data = json.dumps(body).encode()
            if stream:
                data = b'data: ' + data + b'\n\n'
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream' if stream else 'application/json')
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            # The fixture owner can close an in-flight response on Thread input or quit.
            with suppress(BrokenPipeError, ConnectionResetError):
                self.wfile.write(data)

    return ThreadingHTTPServer(('127.0.0.1', 0), Handler)



def is_runtime_context(item):
    return item.get('role') == 'developer' and any(
        block.get('text', '').startswith(('Shellboy event v1:', 'Shellboy context v1:'))
        for block in item.get('content', [])
    )


def capture(binary):
    frames = []

    def snap(terminal, name, caption, ticks):
        screen = terminal.cells()
        if not screen.splitlines()[0].strip().endswith(('$', str(PROJECT))) and name not in ('command',):
            raise ValueError(f'Working folder is not fully visible in {name}:\n{screen}')
        if re.search(r'/Users/|shop-demo-|Traceback|Error:', screen):
            raise ValueError(f'Unexpected text in {name}:\n{screen}')
        frames.append({'name': name, 'caption': caption, 'ticks': ticks,
                       'cells': [row.copy() for row in terminal.screen.buffer], 'text': screen})

    with disposable_project() as project, TemporaryDirectory(prefix='shop-demo-') as tmp:
        root = Path(tmp)
        tools = root / 'bin'
        tools.mkdir()
        (tools / 'shellboy').symlink_to(binary)
        path = str(tools) + os.pathsep + os.environ['PATH']
        (project / 'checkout.py').write_text('def total(price, shipping):\n    return price + shipping + shipping\n')
        (project / 'check_shipping.py').write_text(
            'from checkout import total\n'
            'print("Checkout shipping check")\n'
            'actual = total(10, 5)\n'
            'if actual != 15:\n'
            '    print(f"Shipping: FAIL (expected $15, got ${actual})")\n'
            '    raise SystemExit(1)\n'
            'print(f"Shipping: PASS (${actual}, one fee per order)")\n')
        release_test, release_child, release_question, ask_saved = (Event() for _ in range(4))
        ids = {}
        with model() as server:
            class Story(server.RequestHandlerClass):
                def do_POST(self):
                    body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
                    if self.path != '/v1/responses':
                        return self.send_error(404)
                    last = next(item for item in reversed(body['input']) if not is_runtime_context(item))
                    output = last.get('output', '')
                    call = last.get('call_id') if last.get('type') == 'function_call_output' else None
                    text = json.dumps(last)
                    if call == 'test' and release_test.wait(35):
                        return self.tool('create', 'shellboy thread create --parent-thread "$SHELLBOY_THREAD_ID"')
                    if call in ('create', 'ask'):
                        key = 'thread_id' if call == 'create' else 'message_id'
                        result = json.loads(json.loads(output)['output'])
                        assert result['ok'], result
                        ids[key] = result['result'][key]
                        if call == 'create':
                            return self.tool('ask', f'shellboy message ask --thread {ids[key]} --text {shlex.quote(CHILD)}')
                        ask_saved.set()
                        return self.say('I asked a helper to check the calculation.')
                    if call == 'reply':
                        return self.say('I sent the cause back.')
                    if call == 'human' or (last.get('role') == 'assistant' and HUMAN in text):
                        return self.say('I will wait for your answer before changing checkout.')
                    if call == 'fix':
                        return self.tool('retest', TEST)
                    if call == 'retest':
                        ran = json.loads(output)
                        assert ran['exit_code'] == 0 and 'Shipping: PASS' in ran['output'], ran
                        return self.say(DONE)
                    if ANSWER in text:
                        return self.tool('fix', FIX)
                    if CAUSE in text and release_question.wait(35):
                        return self.tool('human', f'shellboy message ask --text {shlex.quote(HUMAN)}')
                    if CHILD in text and release_child.wait(90) and ask_saved.is_set():
                        return self.tool('reply', f'shellboy message reply --message {ids["message_id"]} --text {shlex.quote(CAUSE)}')
                    if QUESTION in text:
                        return self.tool('test', TEST)
                    self.send_error(400, 'unexpected synthetic request')
            server.RequestHandlerClass = Story
            worker = Thread(target=server.serve_forever)
            home = root / 'isolated-home'
            default = home / 'Library/Application Support/shellboy'
            default.mkdir(parents=True)
            data = default / 'data'
            config = default / 'config.toml'
            config.write_text('default_connection="demo"\ndefault_model="example"\n' + f'[connections.demo]\nbase_url="http://127.0.0.1:{server.server_port}/v1"\n' + '[ui]\ncopy_backend="osc52"\nbell=false\n' + 'palette="dark"\n' + 'language="en"\nsend_key="enter"\n')
            # The shared PTY helper checks this copy before launch. The wrapper
            # ignores its explicit arguments, so the executable uses its defaults.
            (root/'config.toml').write_bytes(config.read_bytes())
            wrapper = root / 'launch'
            rc = root / 'bashrc'
            rc.write_text("PS1='\\w $ '\n")
            environment = f'export PATH={shlex.quote(path)} LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8\n'
            wrapper.write_text('#!/bin/sh\n' + environment + f'cd {shlex.quote(str(project))} || exit\nexport BASH_SILENCE_DEPRECATION_WARNING=1\nexec /bin/bash --noediting --rcfile '+shlex.quote(str(rc))+' -i\n')
            wrapper.chmod(0o700)
            args = [str(binary), '--data-dir', str(data)]
            t = None

            def launch():
                terminal = Terminal(wrapper, root=root, cols=80, rows=22, palette='dark',
                                    synthetic_child=True)
                terminal.prompt(f'{PROJECT} $')
                return terminal

            def pending(text, question):
                _, separator, tail = text.partition('Pending replies')
                return bool(separator and question in '\n'.join(tail.splitlines()[1:3]))

            def key(terminal, row):
                terminal.send(f'\x1b[<0;5;{row}M\x1b[<0;5;{row}m')

            worker.start()
            try:
                t = launch()
                t.send('shellboy\r')
                t.expect(lambda text: 'Ctrl+T Threads' in text and str(PROJECT) in text, 'initial TUI')
                for i in range(15, len(QUESTION) + 5, 5):
                    before = min(i, len(QUESTION))
                    t.send(QUESTION[i - 5 if i > 15 else 0:before])
                    t.expect(lambda text: QUESTION[:before] in text, 'typing the task')
                    snap(t, 'task', 'Fix a failing checkout test', 20 if before < len(QUESTION) else 180)
                if not {(11, 2), (11, 3)}.issubset(t.cursor_reports):
                    raise RuntimeError('The terminal did not complete the Unicode width probe')
                t.send('\r')
                t.expect(lambda text: 'Shipping: FAIL' in text, 'failed test output')
                snap(t, 'failing', 'The checkout test fails', 300)
                release_test.set()
                t.expect(lambda text: pending(text, CHILD) and 'Completed' in text, 'helper duty')
                snap(t, 'owed', 'Helper owes a reply', 370)
                if 'Shipping: FAIL' not in t.cells():
                    raise RuntimeError('The failed test must be visible above the helper duty:\n' + t.cells())
                identity = (data / 'endpoint.json').read_bytes()
                t.send('\x11')
                t.prompt(f'{PROJECT} $', fresh=True)
                t.send('exit\r')
                t.finish()
                t = launch()
                snap(t, 'closed', 'Close the terminal', 200)
                for i, letter in enumerate('shellboy', 1):
                    t.send(letter)
                    t.prompt(f'{PROJECT} $ ' + 'shellboy'[:i])
                    snap(t, 'command', 'Reopen Shellboy', 15)
                snap(t, 'command', 'Reopen Shellboy', 80)
                t.send('\r')
                t.expect(lambda text: 'Ready for input' in text and 'Ctrl+T Threads' in text, 'reopened TUI')
                if (data / 'endpoint.json').read_bytes() != identity:
                    raise RuntimeError('Reopen did not attach to the same owner')
                t.send('\x14')
                t.expect(lambda text: 'Conversations' in text and 'The checkout test fails' in text and CHILD[:8] in text, 'saved conversation list')
                t.send('\r')
                t.expect(lambda text: pending(text, CHILD) and 'Shipping: FAIL' in text,
                         'same helper duty and loaded history after reopening')
                snap(t, 'reopened', 'Helper still owes a reply', 350)
                release_child.set()
                t.expect(lambda text: any(CAUSE in row and 'Model · Reply:' in row for row in text.splitlines())
                         and not pending(text, CHILD), 'helper reply wakes the parent')
                snap(t, 'arrived', 'The reply wakes the work', 350)
                release_question.set()
                t.expect(lambda text: CAUSE in text and pending(text, HUMAN) and not pending(text, CHILD), 'helper wakes the parent')
                snap(t, 'question', 'You owe a reply', 420)
                t.send('/replies\r')
                t.expect(lambda text: 'Enter Reply' in text and HUMAN in text, 'reply chooser')
                t.send('\r')
                t.expect(lambda text: 'Replying to' in text, 'reply composer')
                for i, letter in enumerate(ANSWER, 1):
                    t.send(letter)
                    t.expect(lambda text: ANSWER[:i] in text, 'typing the decision')
                    snap(t, 'answer', 'Answer the shipping question', 20 if i < len(ANSWER) else 160)
                t.send('\r')
                t.expect(lambda text: 'Message · Reply' in text, 'accepted reply')
                t.send('\x1b')
                text = t.expect(lambda text: DONE in text and any(TEST in line and 'exit 0' in line for line in text.splitlines()), 'fixed checkout')
                row = next(i for i, line in enumerate(text.splitlines(), 1) if TEST in line)
                key(t, row)
                t.expect(lambda text: 'Shipping: PASS' in text, 'expanded passing test')
                if DONE not in t.text():
                    t.send('\x1b[1;5F')
                t.expect(lambda text: 'Shipping: PASS' in text and DONE in text, 'passing test beside final answer')
                snap(t, 'last', 'The checkout test passes', 300 + 200)
                t.send('\x11')
                t.prompt(f'{PROJECT} $', fresh=True)
                t.send('exit\r')
                t.finish()
            finally:
                release_test.set()
                release_child.set()
                release_question.set()
                try:
                    if t and t.master is not None:
                        if t.process.poll() is None:
                            t.process.kill()
                            t.process.wait()
                        t.close(force=True)
                    if (data / 'endpoint.json').exists():
                        subprocess.run(args + ['shutdown'], cwd=project, check=True, timeout=60,
                                       env={'HOME': str(home), 'PATH': path, 'TMPDIR': str(home / 'tmp')},
                                       stdout=subprocess.DEVNULL)
                finally:
                    server.shutdown()
                    worker.join()
    return frames


def resolve_colors(frames):
    pairs = {}
    for frame in frames:
        cells = []
        for row in frame['cells']:
            colored = []
            for glyph, fg, bg in row:
                fg = FOREGROUND if fg == 'default' else fg
                bg = BACKGROUND if bg == 'default' else bg
                if glyph and glyph != ' ':
                    rendered = readable(fg, bg)
                    ratio = contrast(rendered, bg)
                    if ratio < 4.5:
                        raise ValueError(f'Insufficient contrast: {rendered} on {bg}: {ratio}')
                    pairs[(fg, bg)] = (rendered, ratio)
                    fg = rendered
                colored.append((glyph, fg, bg))
            cells.append(colored)
        frame['cells'] = cells
    return pairs


def contrast_report(pairs):
    lines = ['WCAG contrast before and after adjustment (solid sRGB colors, before antialiasing).',
             'Named palette against the default terminal background:',
             'Name          VS Code  Before  Rendered  After']
    for i, fg in enumerate(ANSI_DARK):
        name = ('Bright ' if i >= 8 else '') + ANSI_NAMES[i % 8]
        adjusted = readable(fg, BACKGROUND)
        lines.append(f'{name:14} #{fg} {contrast(fg, BACKGROUND):6.2f}  #{adjusted}  '
                     f'{contrast(adjusted, BACKGROUND):5.2f}')
    lines += ['', 'Captured terminal foreground/background pairs:',
              'Original  Background  Before  Rendered  After']
    for (fg, bg), (adjusted, ratio) in sorted(pairs.items()):
        lines.append(f'#{fg}   #{bg}    {contrast(fg, bg):6.2f}  #{adjusted}  {ratio:5.2f}')
    lines.extend(('', f'Caption white on #{CAPTION_BG}: {contrast("ffffff", CAPTION_BG):.2f}:1',
                  f'Minimum across captured terminal text: {min(v[1] for v in pairs.values()):.2f}:1'))
    return '\n'.join(lines) + '\n'


def render(frames, scratch, evidence, output):
    report = contrast_report(resolve_colors(frames))
    (scratch / 'frames.json').write_text(json.dumps(frames))
    subprocess.run(['swift', str(Path(__file__).with_name('render-readme-demo.swift')),
                    str(scratch), BACKGROUND, CAPTION_BG], check=True)
    if evidence:
        (evidence / 'contrast.txt').write_text(report)
        starts = {}
        second = 0
        index = 0
        for i, frame in enumerate(frames):
            starts[frame['name']] = i
            while second * 100 < index + frame['ticks']:
                shutil.copyfile(scratch / f'{i}.png', evidence / f'{second:02d}.png')
                (evidence / f'{second:02d}.txt').write_text(frame['text'] + '\n')
                second += 1
            index += frame['ticks']
        starts.update(first=0, last=len(frames)-1)
        for name, i in starts.items():
            shutil.copyfile(scratch / f'{i}.png', evidence / f'dark-{name}.png')
            (evidence / f'dark-{name}.txt').write_text(frames[i]['text'] + '\n')
    print(report, end='')
    ticks = sum(frame['ticks'] for frame in frames)
    if not 3000 <= ticks <= 4000:
        raise ValueError(f'GIF must run 30-40 seconds, got {ticks/100}')
    manifest = ''.join(f"file '{i}.png'\nduration {frame['ticks']/100:.2f}\n"
                       for i, frame in enumerate(frames))
    (scratch / 'frames.txt').write_text(manifest + f"file '{len(frames)-1}.png'\n")
    subprocess.run(['ffmpeg', '-nostdin', '-v', 'error', '-f', 'concat', '-safe', '1',
                    '-i', 'frames.txt', '-filter_complex',
                    'fps=20,split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=none',
                    '-t', str(ticks/100), '-map_metadata', '-1', '-loop', '0', 'demo.gif'],
                   cwd=scratch, check=True)
    data = (scratch / 'demo.gif').read_bytes()
    if len(data) > MAX_BYTES:
        raise ValueError(f'GIF is {len(data)} bytes; maximum is {MAX_BYTES}')
    output.write_bytes(data)
    print(f'{output}: {len(data)} bytes, {ticks/100:.2f} seconds')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True, help='trusted Core binary')
    parser.add_argument('--out', type=Path, default=ROOT / 'docs/assets/shellboy-demo.gif')
    parser.add_argument('--evidence', type=Path, help='write PNGs and terminal text here')
    args = parser.parse_args()
    if {'SHELLBOY_SOCKET', 'SHELLBOY_INSTANCE', 'SHELLBOY_ORIGIN'} & os.environ.keys():
        parser.error('unset SHELLBOY_SOCKET, SHELLBOY_INSTANCE and SHELLBOY_ORIGIN first')
    binary = args.binary.resolve(strict=True)
    if args.evidence:
        args.evidence.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix='shop-frames-') as scratch:
        render(capture(binary), Path(scratch), args.evidence, args.out)


if __name__ == '__main__':
    pty_capture.BOUNDARY = re.compile(pty_capture.BOUNDARY.pattern + rb'|\x1b\[\??6n')
    main()
