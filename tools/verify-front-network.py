#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""One isolated native network journey. Reuses the front-proxy protocol fixtures."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import runpy
import shutil
import socket
import sqlite3
import subprocess
import time
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")


def run(args):
    fixtures = runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    with fixtures['fixture_home']('fury-network-ui-') as name, contextlib.ExitStack() as stack:
        home = Path(name)
        origin = stack.enter_context(fixtures['serve'](fixtures['origin']('198.51.100.24')))
        front = stack.enter_context(fixtures['serve'](fixtures['proxy']('front-user', 'front-password', {'check.invalid:80': origin.server_address})))
        agent = fixtures['Agent'](args.agent.resolve(), args.core.resolve(), home)
        app = None
        log = None
        try:
            agent.start()
            config = dict(enabled=True, kind='http', host='127.0.0.1', port=front.server_address[1], username='front-user', password='front-password', clear_auth=False)
            expected = agent.call('network.front_proxy.set', config)
            start = time.monotonic()
            for _ in range(10):
                discovery = agent.call('network.front_proxy.system')
                assert discovery['status'] in ('ready', 'off', 'pac', 'unsupported', 'invalid', 'unavailable')
                assert 'password' not in json.dumps(discovery) and 'AutoConfigURL' not in json.dumps(discovery)
            print('PASS actual read-only system discovery (10 calls, total {:.3f}s, status={}, candidates={})'.format(time.monotonic() - start, discovery['status'], len(discovery['candidates'])))
            origin.check_status = 429
            env = {**agent.env, 'FURY_AGENT': str(args.agent.resolve()),
                   'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS': '--remote-debugging-port=9331',
                   'WEBVIEW2_USER_DATA_FOLDER': str(home / 'webview')}
            with socket.socket() as test_port:
                test_port.bind(('127.0.0.1', 9331))
            log = (home / 'desktop.log').open('wb')
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
            import urllib.request
            deadline = time.monotonic() + 25
            while time.monotonic() < deadline:
                assert app.poll() is None, 'The native candidate exited before its WebView was ready'
                try:
                    with urllib.request.urlopen('http://127.0.0.1:9331/json/version', timeout=1):
                        break
                except OSError:
                    time.sleep(.2)
            else:
                raise AssertionError('Native WebView debugging endpoint was not ready')
            result = subprocess.run(['node', str(Path(__file__).with_suffix('.mjs')), 'http://127.0.0.1:9331', str(front.server_address[1]), f'http://127.0.0.1:{origin.server_address[1]}'], timeout=90)
            assert result.returncode == 0, 'Native control journey must pass'
            assert agent.process.poll() is None, 'Unconfigured update rejection leaves the actual owning Agent running'
            origin.check_status = 429
            native = subprocess.run([shutil.which('pwsh') or 'powershell', '-NoProfile', '-File', str(Path(__file__).with_name('verify-front-proxy-ui.ps1')),
                                     '-FuryProcessId', str(app.pid), '-FrontPort', str(front.server_address[1]),
                                     '-ExpectCheckerRejection', '-Screenshot', 'dist-win/maturity-network-native-minimum.png'],
                                    env=env, creationflags=subprocess.CREATE_NO_WINDOW, timeout=60, capture_output=True)
            print(native.stdout.decode('utf-8', errors='replace'))
            if native.stderr:
                print(native.stderr.decode('utf-8', errors='replace'))
            assert native.returncode == 0, f'Native accessibility and minimum-width flow must pass (exit {native.returncode})'
            assert agent.call('network.front_proxy.get') == expected, 'Independent IPC readback matches the saved UI entry'
            assert agent.call('network.front_proxy.system') == discovery, 'Reading/following never edits OS proxy settings'
            with contextlib.closing(sqlite3.connect(home / 'fury.db')) as db:
                value = db.execute("SELECT value FROM agent_settings WHERE key='front_proxy'").fetchone()[0]
                assert value.startswith('fury:v1:') and 'front-password' not in value
            print('PASS independent IPC/SQLite readback retains the entry and encrypted authentication')
        finally:
            if app and app.poll() is None:
                subprocess.run([shutil.which('pwsh') or 'powershell', '-NoProfile', '-Command',
                                f'(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null'],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               creationflags=subprocess.CREATE_NO_WINDOW, timeout=5)
                try:
                    app.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=5)
            agent.stop()
            if log:
                log.close()
            # WebView descendants may briefly retain the task-owned profile.
            time.sleep(1)
    assert not home.exists(), 'Native network fixture is reclaimed after consumers exit'
    print('NETWORK_FIXTURE_CLEANUP: PASS; SYSTEM_SETTINGS_UNCHANGED: PASS')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', type=Path, required=True)
    parser.add_argument('--desktop', type=Path, required=True)
    parser.add_argument('--core', type=Path, required=True)
    run(parser.parse_args())
