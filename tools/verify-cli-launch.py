#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual standalone CLI -> local proxy -> Chromium, with disposable data only."""

import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import runpy
import signal
import subprocess
import sys
from urllib.parse import urlsplit

if os.name == 'nt':
    import psutil

HERE = Path(__file__).resolve().parent
HELPERS = runpy.run_path(str(HERE / 'verify-front-proxy.py'))
WS = runpy.run_path(str(HERE.parent / 'core/verify/cdp.py'))['WS']
BACKUP = runpy.run_path(str(HERE / 'verify-backup.py'))
WAIT = BACKUP['wait']
LINUX = runpy.run_path(str(HERE / 'verify-linux.py')) if os.name != 'nt' else None
PERSONA = HERE.parent / 'shared/personas/windows-11-rtx4060-1920x1080.json'


def run_case(args, name, response, status, flags, expected, position=None):
    with HELPERS['fixture_home']('fury-cli-launch-') as directory:
        home = Path(directory)
        with contextlib.ExitStack() as stack:
            checker = stack.enter_context(HELPERS['serve'](HELPERS['origin']('203.0.113.42')))
            checker.check_body = json.dumps(response).encode()
            checker.check_status = status
            page_server = stack.enter_context(HELPERS['serve'](HELPERS['origin']('203.0.113.42')))
            proxy = stack.enter_context(HELPERS['serve'](HELPERS['proxy'](
                'CLI_USER', 'CLI_PASSWORD', {
                    'check.invalid:80': checker.server_address,
                    'browse.invalid:80': page_server.server_address,
                })))
            profile = home / 'browser'
            env = os.environ.copy()
            env.update(FURY_HOME=str(home), FURY_IP_CHECK='http://check.invalid/json?TOKEN_SECRET',
                       FURY_CORE=str(args.core.resolve()), NO_PROXY='', no_proxy='')
            if LINUX:
                for key, directory in {'HOME': 'user', 'XDG_RUNTIME_DIR': 'runtime',
                                       'XDG_CONFIG_HOME': 'config', 'XDG_DATA_HOME': 'data',
                                       'XDG_CACHE_HOME': 'cache'}.items():
                    path = home / directory
                    path.mkdir(mode=0o700)
                    env[key] = str(path)
            command = [str(args.agent.resolve()), 'launch', str(PERSONA), '--proxy',
                       f'http://CLI_USER:CLI_PASSWORD@127.0.0.1:{proxy.server_address[1]}',
                       '--profile-dir', str(profile), '--debug-port', '0', '--background', *flags]
            client = None
            descendants = []
            with (home / 'cli.log').open('wb') as log:
                process = subprocess.Popen(command, env=env, stdout=log, stderr=log,
                                           start_new_session=os.name != 'nt',
                                           creationflags=subprocess.CREATE_NO_WINDOW if os.name == 'nt' else 0)
                try:
                    def endpoint():
                        if process.poll() is not None:
                            raise AssertionError(f'{name}: CLI exited before browser became ready')
                        active = profile / 'DevToolsActivePort'
                        if not active.exists():
                            return None
                        lines = active.read_text().splitlines()
                        return f'ws://127.0.0.1:{lines[0]}{lines[1]}' if len(lines) > 1 else None

                    client = WS(WAIT(endpoint, f'{name}: standalone browser endpoint', 25))
                    if os.name == 'nt':
                        descendants = psutil.Process(process.pid).children(recursive=True)

                    def start_tab():
                        pages = client.call('Target.getTargets', {})['targetInfos']
                        return next((page['targetId'] for page in pages
                                     if page['type'] == 'page' and page['url'].startswith('http://fury.invalid/')), None)

                    target = WAIT(start_tab, 'CLI start tab', 10)
                    session = client.call('Target.attachToTarget', dict(targetId=target, flatten=True))['sessionId']

                    def evaluate(expression):
                        reply = client.call('Runtime.evaluate', dict(expression=expression, returnByValue=True,
                                                                      awaitPromise=True), session)
                        assert 'exceptionDetails' not in reply, f'{name}: browser script failed'
                        return reply['result'].get('value')

                    probe = WAIT(lambda: evaluate("document.querySelector('a[href$=\"/probe/\"]')?.href"),
                                 'Secure local probe link', 10)
                    client.call('Page.navigate', dict(url=probe), session)
                    WAIT(lambda: evaluate('isSecureContext && document.readyState === "complete"'),
                         'Secure probe page ready', 15)
                    actual = evaluate('({timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,'
                                      'languages:[...navigator.languages],ui:Intl.NumberFormat().resolvedOptions().locale})')
                    assert actual == expected, f'{name}: actual browser fingerprint {actual} != {expected}'
                    if position is not None:
                        parsed = urlsplit(probe)
                        client.call('Browser.grantPermissions', dict(permissions=['geolocation'],
                                    origin=f'{parsed.scheme}://{parsed.netloc}'))
                        coordinates = evaluate('new Promise(resolve=>navigator.geolocation.getCurrentPosition('
                                               'p=>resolve([p.coords.latitude,p.coords.longitude]),'
                                               '()=>resolve(null),{timeout:5000}))')
                        assert coordinates == position, f'{name}: actual geolocation mismatch'
                    client.call('Page.navigate', dict(url='http://browse.invalid/browse'), session)
                    WAIT(lambda: evaluate('document.title') == 'Fury two-hop verified', 'Actual exit-proxied page', 10)
                    assert 'check.invalid:80' in proxy.targets
                    assert 'browse.invalid:80' in proxy.targets
                    with contextlib.suppress(Exception):
                        client.call('Browser.close', {})
                    process.wait(timeout=20)
                    assert process.returncode == 0, f'{name}: CLI did not exit normally'
                finally:
                    if client:
                        if process.poll() is None:
                            with contextlib.suppress(Exception):
                                client.call('Browser.close', {})
                        client.close()
                    if process.poll() is None:
                        if os.name == 'nt':
                            with contextlib.suppress(psutil.NoSuchProcess):
                                descendants = psutil.Process(process.pid).children(recursive=True)
                            for child in reversed(descendants):
                                with contextlib.suppress(psutil.NoSuchProcess):
                                    child.terminate()
                        else:
                            os.killpg(process.pid, signal.SIGTERM)
                        process.terminate()
                        process.wait(timeout=10)
                    if os.name == 'nt':
                        _, alive = psutil.wait_procs(descendants, timeout=10)
                        assert not alive, f'{name}: owned browser descendants still running'
                    else:
                        LINUX['stop_fixture_processes'](home)
            text = (home / 'cli.log').read_text(encoding='utf-8', errors='replace')
            assert not any(secret in text for secret in ('TOKEN_SECRET', 'CLI_PASSWORD', 'PRIVATE_CHECKER_RESPONSE'))
            if status != 200:
                assert 'checker_no_ip' in text
            if name == 'unavailable':
                assert 'launching with UTC' in text and 'launching with en-US' in text
                assert 'launching without geolocation' in text
            if name == 'language':
                assert 'launching with en-US' not in text
            print(f'CLI_RUNTIME {name}: PASS (actual timezone/languages/UI/position; checker and page use exit; normal stop)', flush=True)
    assert not home.exists(), 'The owned CLI/browser scratch must be reclaimed'


def run(args):
    print('CLI_AGENT_SHA256', hashlib.sha256(args.agent.read_bytes()).hexdigest(), flush=True)
    full = dict(ip='203.0.113.42', country='SG', timezone='Asia/Singapore', loc='1.3521,103.8198')
    cases = [
        ('automatic', full, 200, [], dict(timezone='Asia/Singapore', languages=['en-GB', 'en-US', 'en'], ui='en-GB'), [1.3521, 103.8198]),
        ('overrides', full, 200, ['--timezone', 'Europe/Paris', '--country', 'DE', '--geo', '48.8566,2.3522'],
         dict(timezone='Europe/Paris', languages=['de-DE', 'de', 'en-US', 'en'], ui='de'), [48.8566, 2.3522]),
        ('language', dict(ip='203.0.113.42'), 200, ['--lang', 'fr-FR,fr'],
         dict(timezone='UTC', languages=['fr-FR', 'fr'], ui='fr'), None),
        ('language-country', full, 200, ['--country', 'DE', '--lang', 'fr-FR,fr'],
         dict(timezone='Asia/Singapore', languages=['fr-FR', 'fr'], ui='fr'), [1.3521, 103.8198]),
        ('unavailable', dict(error='PRIVATE_CHECKER_RESPONSE'), 429, [],
         dict(timezone='UTC', languages=['en-US', 'en'], ui='en-US'), None),
    ]
    for case in cases:
        run_case(args, *case)
    print('CLI_RUNTIME_CLEANUP: PASS (all owned browser/CLI processes and scratch reclaimed; no user settings changed)', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', type=Path, required=True)
    parser.add_argument('--core', type=Path, required=True)
    parser.add_argument('--session-root', type=Path)
    args = parser.parse_args()
    if LINUX and not args.session_root:
        with LINUX['native_display'](True), HELPERS['fixture_home']('fury-cli-session-') as name:
            root, env = Path(name), dict(os.environ)
            for key in ('DBUS_SESSION_BUS_ADDRESS', 'FURY_HOME', 'FURY_SOCKET',
                        'GNOME_KEYRING_CONTROL', 'SSH_AUTH_SOCK', 'WAYLAND_DISPLAY'):
                env.pop(key, None)
            for key, directory in {'HOME': 'user', 'XDG_RUNTIME_DIR': 'runtime',
                                   'XDG_CONFIG_HOME': 'config', 'XDG_DATA_HOME': 'data',
                                   'XDG_CACHE_HOME': 'cache', 'TMPDIR': 'tmp'}.items():
                path = root / directory
                path.mkdir(mode=0o700)
                env[key] = str(path)
            command = ['dbus-run-session', '--', sys.executable, str(Path(__file__).resolve()),
                       '--agent', str(args.agent.resolve()), '--core', str(args.core.resolve()),
                       '--session-root', str(root)]
            process = subprocess.Popen(command, env=env, start_new_session=True)
            try:
                assert process.wait(timeout=180) == 0, 'Isolated Linux CLI acceptance'
            finally:
                if process.poll() is None:
                    os.killpg(process.pid, signal.SIGTERM)
                    process.wait(timeout=10)
                LINUX['stop_fixture_processes'](root)
    elif LINUX:
        with BACKUP['secret_service'](args.session_root):
            run(args)
    else:
        run(args)
