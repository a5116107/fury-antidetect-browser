#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Exercise supplier extraction through local front/exit fixtures, never live APIs."""
import argparse
import concurrent.futures
import contextlib
import http.server
import json
import os
from pathlib import Path
import runpy
import shutil
import socket
import sqlite3
import subprocess
import threading
import time
import uuid
from urllib.parse import parse_qs, urlsplit

base = runpy.run_path(str(Path(__file__).with_name('verify-proxy-import.py')))
Server, serve, Agent = (base[k] for k in ('Server', 'serve', 'Agent'))
helpers = base['helpers']
ui_helpers = runpy.run_path(str(Path(__file__).with_name('verify-proxy-session.py')))
URL = 'http://global.rrp.bestgo.work:8089/gen?count=2'
SCOPE = 'source-fixture'
PROVIDER = 'bestgo'


def supplier(lines):
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            mode = parse_qs(urlsplit(self.path).query).get('fixture', ['text'])[0]
            self.server.calls.append(mode)
            self.server.started.set()
            if mode == 'slow':
                time.sleep(10)
                return
            status = 429 if mode == 'limited' else 302 if mode == 'redirect' else 200
            body = '\n'.join(lines).encode()
            if mode in ('error', 'limited'):
                body = b'{"error":"SUPPLIER_TOKEN_SECRET fixture-password"}'
            if mode == 'json':
                body = json.dumps({'data': {'list': lines}}).encode()
            if mode == 'huge':
                body = b'x' * (512*1024 + 1)
            self.send_response(status)
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Connection', 'close')
            if mode == 'redirect':
                self.send_header('Location', 'http://127.0.0.1:1/SECRET')
            self.end_headers()
            with contextlib.suppress(OSError):
                self.wfile.write(body)
        def log_message(self, *args):
            pass
    server = Server(('127.0.0.1', 0), Handler)
    server.calls, server.started = [], threading.Event()
    return server


def config(mode='text'):
    return {'provider': PROVIDER, 'url': URL+'&TOKEN=SUPPLIER_TOKEN_SECRET&fixture='+mode, 'allow_http': True,
            'response': 'json' if mode == 'json' else 'text', 'json_path': 'data.list' if mode == 'json' else '',
            'fields': ['host', 'port', 'username', 'password']}


def operation(agent, action, **kwargs):
    return agent.call('proxies.source', {'scope': SCOPE, 'provider': PROVIDER, 'action': action, **kwargs})


def fetch(agent, mode='text', **kwargs):
    return operation(agent, 'fetch', config=config(mode), request_id=str(uuid.uuid4()), **kwargs)


def reject(agent, action, code, **kwargs):
    result = agent.call('proxies.source', {'scope': SCOPE, 'provider': PROVIDER, 'action': action, **kwargs}, error=True, code=code)
    assert 'SECRET' not in result and 'fixture-password' not in result, 'Errors never reflect supplier content'
    return result


def ui(args, agent, home, url):
    saved = agent.call('proxies.list')[0]
    checked = agent.call('proxies.check', {'id': saved['id'], 'url': '', 'checker_url': 'http://check.invalid/json'})
    assert checked['ok'] and checked['country'] == 'SG'
    env = {**agent.env, 'FURY_AGENT': str(args.agent.resolve()),
           'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS': '--remote-debugging-port=9331',
           'WEBVIEW2_USER_DATA_FOLDER': str(home/'webview')}
    with socket.socket() as s:
        s.bind(('127.0.0.1', 9331))
    for mode in ['responsive', 'main', 'minimum', 'restart']:
        app = None
        with (home/'desktop.log').open('ab') as log:
            try:
                app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log,
                                       creationflags=subprocess.CREATE_NO_WINDOW)
                import urllib.request
                end = time.monotonic()+25
                while time.monotonic() < end:
                    assert app.poll() is None, 'Fixture desktop must remain running'
                    try:
                        with urllib.request.urlopen('http://127.0.0.1:9331/json/version', timeout=1):
                            break
                    except OSError:
                        time.sleep(.2)
                else:
                    raise AssertionError('Native WebView did not become ready')
                ui_helpers['window_size'](app.pid, 900 if mode == 'minimum' else 1280, 560 if mode == 'minimum' else 800)
                done = subprocess.run(['node', str(Path(__file__).with_suffix('.mjs')),
                                       'http://127.0.0.1:9331', mode, url], timeout=110)
                assert done.returncode == 0, 'Native supplier journey must pass'
            finally:
                if app is not None:
                    if app.poll() is None:
                        subprocess.run([shutil.which('pwsh') or 'powershell','-NoProfile','-Command',f'(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null'],
                                       stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW,timeout=5)
                        try: app.wait(timeout=8)
                        except subprocess.TimeoutExpired: app.terminate(); app.wait(timeout=5)
                    time.sleep(1)
        # An ordinary native close shuts down its idle agent. Reconnect the same
        # fixture process/data identity instead of silently changing homes.
        agent.stop();agent.start()
    print('PASS native source UI, minimum viewport, save/reopen and process restart')


def run(args):
    assert not args.desktop or os.name == 'nt', 'The existing WebView UI acceptance targets Windows'
    with helpers['fixture_home'](prefix='fury-proxy-source-') as name, contextlib.ExitStack() as stack:
        home = Path(name)
        target = stack.enter_context(serve(base['origin']()))
        exit_server = stack.enter_context(serve(base['exit_proxy']({'socks5'}, {'check.invalid:80': target.server_address})))
        exit_name = f'source.exit.invalid:{exit_server.server_address[1]}'
        lines = [f'socks5://fixture-user:fixture-password@{exit_name}',
                 f'{exit_name}:fixture-user2:fixture-password']
        supplier_server = stack.enter_context(serve(supplier(lines)))
        front = stack.enter_context(serve(helpers['proxy']('front-user','front-password', {
            'global.rrp.bestgo.work:8089': supplier_server.server_address, exit_name: exit_server.server_address})))
        agent = Agent(args.agent.resolve(), home/'missing-core.exe', home)
        front_config = {'enabled':True, 'kind':'http', 'host':'127.0.0.1', 'port':front.server_address[1],
                        'username':'front-user','password':'front-password','clear_auth':False}
        try:
            agent.start()
            reject(agent,'fetch','src.frontRequired', config=config(), request_id=str(uuid.uuid4()))
            assert not front.targets and not supplier_server.calls
            agent.call('network.front_proxy.set', front_config)
            early=str(uuid.uuid4())
            operation(agent,'cancel',request_id=early)
            reject(agent,'fetch','src.cancelled',config=config(),request_id=early)
            assert not supplier_server.calls, 'Fast cancellation fences registration before quota-consuming request'
            saved = fetch(agent)
            assert 'SUPPLIER_TOKEN_SECRET' not in json.dumps(saved) and 'fixture-password' not in json.dumps(saved)
            assert saved['parameters'] == [{'name':'count','value':'2'}]
            assert front.targets == ['global.rrp.bestgo.work:8089']
            assert not agent.call('proxies.list')
            preview = operation(agent,'preview',source_id=saved['source_id'],protocol='http')
            assert len(preview['rows']) == 2 and all(r['status']=='valid' for r in preview['rows'])
            assert 'fixture-user' not in json.dumps(preview) and 'fixture-password' not in json.dumps(preview)
            print('PASS explicit fetch uses only saved front; redacted preview makes no inventory write')
            for mode,code in [('limited','src.rateLimited'),('error','src.empty'),('redirect','src.httpError'),('huge','src.tooLarge')]:
                reject(agent,'fetch',code,config=config(mode),request_id=str(uuid.uuid4()))
                assert operation(agent,'get')['source_id'] == saved['source_id']
            assert supplier_server.calls.count('redirect') == 1
            print('PASS 429/error JSON/redirect/oversize preserve prior preview and hide supplier content')

            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                for discard in [False, True]:
                    supplier_server.started.clear()
                    request_id = str(uuid.uuid4())
                    pending = pool.submit(reject,agent,'fetch','src.cancelled',config=config('slow'),request_id=request_id)
                    assert supplier_server.started.wait(2)
                    reject(agent,'fetch','src.busy',config=config(),request_id=str(uuid.uuid4()))
                    start = time.monotonic()
                    if discard:
                        operation(agent,'clear')
                    else:
                        operation(agent,'cancel',request_id=request_id)
                    pending.result(timeout=2)
                    assert time.monotonic()-start < 2
                    current = operation(agent,'get')
                    assert current is None if discard else current['source_id'] == saved['source_id']
            print('PASS cancellation/discard abort in-flight work, prevent resurrection and preserve saved inventory')
            started=time.monotonic()
            reject(agent,'fetch','src.timeout',config=config('slow'),request_id=str(uuid.uuid4()))
            assert 7 < time.monotonic()-started < 10
            assert operation(agent,'get') is None
            print('PASS request timeout is bounded at 8 seconds without creating a preview')

            saved = fetch(agent,'json')
            old = saved['source_id']
            saved = fetch(agent)
            reject(agent,'import','src.changed',source_id=old,protocol='http',selected=[1])
            assert not agent.call('proxies.list')
            checked = operation(agent,'check',source_id=saved['source_id'],protocol='http',line=1,checker_url='http://check.invalid/json')
            assert checked['ok'] and checked['ip']=='203.0.113.42'
            params = {'source_id':saved['source_id'],'protocol':'http','selected':[1],'name_prefix':'API fixture'}
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                results = list(pool.map(lambda _: operation(agent,'import',**params), range(2)))
            assert sum(len(r['saved']) for r in results)==1 and len(agent.call('proxies.list'))==1
            preview = operation(agent,'preview',source_id=saved['source_id'],protocol='http')
            assert [r['line'] for r in preview['rows']] == [2], 'Handled lines stay pinned, never reindexed'
            assert operation(agent,'get',) is not None
            with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
                values = [row[0] for row in db.execute("SELECT value FROM agent_settings WHERE key LIKE 'proxy_source:%'")]
                assert values and all(v.startswith('fury:v1:') and 'SECRET' not in v and 'fixture-password' not in v for v in values)
            agent.stop(); agent.start()
            assert operation(agent,'get')['source_id']==saved['source_id']
            assert operation(agent,'get',) is not None
            other = agent.call('proxies.source',{'scope':'another-operator','provider':PROVIDER,'action':'get'})
            assert other is None
            print('PASS JSON mapping, stale-snapshot rejection, chained check, concurrent idempotent import, encryption and restart scope')

            before = saved['source_id']
            agent.call('network.front_proxy.set',{**front_config,'port':1,'clear_auth':True,'username':'','password':''})
            reject(agent,'fetch','src.network',config=config(),request_id=str(uuid.uuid4()))
            assert operation(agent,'get')['source_id']==before
            agent.call('network.front_proxy.set',front_config)
            print('PASS unavailable front never falls back direct or overwrites previous snapshot')
            if args.desktop:
                # Native journey uses its actual operator scope, not fixture IPC scope.
                ui(args,agent,home,URL)
                inventory = agent.call('proxies.list')
                assert len(inventory) == 2 and all(p['kind'] == 'socks5' for p in inventory), 'Native API import must automatically identify the scheme-free supplier row and preserve its peer URI'
                print('PASS native scheme-free supplier import independently reads back SOCKS5 without a protocol override')
            operation(agent,'clear')
            assert len(agent.call('proxies.list')) >= 1, 'Discard never deletes saved endpoints'
        finally:
            agent.stop()
            logs = (home/'runtime.log').read_text(errors='replace')
            assert 'SUPPLIER_TOKEN_SECRET' not in logs and 'fixture-password' not in logs
    print('PROXY_SOURCE_RUNTIME: PASS (local fixtures only; no provider requests)')


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--agent',type=Path,required=True)
    parser.add_argument('--desktop',type=Path)
    run(parser.parse_args())
