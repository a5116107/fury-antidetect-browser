#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real Windows agent and optional native UI checks, local fixtures only.

python tools/verify-proxy-import.py --agent target/release/fury-agent.exe
Add --desktop PATH after closing the ordinary Fury window (single-instance app).
No screenshot/provider credentials, external checker, or real Fury database.
"""
import argparse
import base64
import contextlib
import concurrent.futures
import http.server
import json
import os
from pathlib import Path
import runpy
import select
import socket
import socketserver
import sqlite3
import subprocess
import sys
import tempfile
import time

helpers = runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
Server, serve, Agent = (helpers[k] for k in ('Server', 'serve', 'Agent'))


def recv_exact(sock, n):
    data = bytearray()
    while len(data) < n:
        part = sock.recv(n - len(data))
        if not part:
            raise ConnectionError('Fixture peer closed')
        data.extend(part)
    return bytes(data)


def exit_proxy(protocols, routes, hide_unauthenticated=False):
    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            s = self.request
            s.settimeout(3)
            try:
                first = recv_exact(s, 1)
                if first == b'\x05':
                    if 'socks5' not in protocols:
                        return
                    methods = recv_exact(s, recv_exact(s, 1)[0])
                    if 2 not in methods:
                        return
                    s.sendall(b'\x05\x02')
                    assert recv_exact(s, 1) == b'\x01'
                    user = recv_exact(s, recv_exact(s, 1)[0]).decode()
                    password = recv_exact(s, recv_exact(s, 1)[0]).decode()
                    good = (user in {'fixture-user', 'fixture-user2', 'ui-user'} or user.startswith('fixture-session-')) and password == 'fixture-password'
                    s.sendall(bytes([1, 0 if good else 1]))
                    if not good:
                        return
                    head = recv_exact(s, 4)
                    if head == b'\x05\x01\x00\x03':
                        host = recv_exact(s, recv_exact(s, 1)[0]).decode()
                    else:
                        return
                    port = int.from_bytes(recv_exact(s, 2), 'big')
                    target = f'{host}:{port}'
                    if target not in routes:
                        return
                    s.sendall(b'\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x00')
                else:
                    if 'http' not in protocols:
                        return
                    head = bytearray(first)
                    while not head.endswith(b'\r\n\r\n') and len(head) < 16384:
                        head.extend(recv_exact(s, 1))
                    lines = head.decode().splitlines()
                    target = lines[0].split()[1]
                    authorization = next((line.split(':', 1)[1].strip() for line in lines[1:] if line.lower().startswith('proxy-authorization:')), '')
                    accepted = {f'Basic {base64.b64encode((u + ":fixture-password").encode()).decode()}' for u in ['fixture-user', 'fixture-user2', 'ui-user']}
                    if authorization not in accepted:
                        if hide_unauthenticated:
                            return
                        s.sendall(b'HTTP/1.1 407 Proxy Authentication Required\r\n\r\n')
                        return
                    if target not in routes:
                        return
                    s.sendall(b'HTTP/1.1 200 Connection Established\r\n\r\n')
                self.server.targets.append(target)
                with socket.create_connection(routes[target], timeout=3) as remote:
                    while True:
                        ready, _, _ = select.select([s, remote], [], [], 15)
                        if not ready:
                            return
                        for peer in ready:
                            data = peer.recv(65536)
                            if not data:
                                return
                            (remote if peer is s else s).sendall(data)
            except (OSError, UnicodeError, ValueError):
                return
    server = Server(('127.0.0.1', 0), Handler)
    server.targets = []
    return server


def origin():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path.startswith('/slow'):
                time.sleep(8)
                return
            limited = self.path.startswith('/limited')
            data = {'error': 'Rate limit hit fixture-password'} if limited else {
                'ip': '203.0.113.42', 'country': 'SG', 'city': 'Fixture City', 'timezone': 'Asia/Singapore'}
            if self.path.startswith('/us'):
                data.update(country='US', city='Fixture US', timezone='America/New_York')
            if self.path.startswith('/jp'):
                data.update(country='JP', city='Fixture Japan', timezone='Asia/Tokyo')
            body = json.dumps(data).encode()
            self.send_response(429 if limited else 200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Connection', 'close')
            self.end_headers()
            self.wfile.write(body)
        def log_message(self, *args):
            pass
    return Server(('127.0.0.1', 0), Handler)


def run(args):
    with helpers['fixture_home'](prefix='fury-proxy-import-') as root, contextlib.ExitStack() as stack:
        home = Path(root)
        target = stack.enter_context(serve(origin()))
        exits = [stack.enter_context(serve(exit_proxy(k, {'check.invalid:80': target.server_address})))
                 for k in ({'http'}, {'socks5'}, {'http', 'socks5'})]
        hosts = [f'{name}.exit.invalid:{server.server_address[1]}' for name, server in zip(('http', 'socks', 'mixed'), exits)]
        front = stack.enter_context(serve(helpers['proxy']('front-user', 'front-password', dict(zip(hosts, [s.server_address for s in exits])))))
        # A directory is not a browser binary. FURY_CORE='.' made the agent
        # stage a 23 MB CDM into the repository; a missing isolated path leaves
        # core discovery confined to the fixture home and installed sidecar.
        agent = Agent(args.agent.resolve(), args.core.resolve() if args.core else home / 'missing-core.exe', home)
        desktop = None
        try:
            agent.start()
            config = {'enabled': True, 'kind': 'http', 'host': '127.0.0.1', 'port': front.server_address[1],
                      'username': 'front-user', 'password': 'front-password', 'clear_auth': False}
            agent.call('network.front_proxy.set', config)
            lines = [f'{h}:fixture-user:fixture-password' for h in hosts]
            text = '\n'.join([lines[0], lines[1], lines[2], lines[0].upper().replace('FIXTURE-USER', 'fixture-user').replace('FIXTURE-PASSWORD', 'fixture-password'), 'bad-input'])
            params = {'text': text, 'protocol': 'auto', 'checker_url': 'http://check.invalid/json'}
            preview = agent.call('proxies.previewImport', params)
            assert len(preview['rows']) == 5 and preview['rows'][3]['status'] == 'duplicate'
            assert preview['rows'][4]['status'] == 'error'
            assert 'fixture-password' not in json.dumps(preview) and 'fixture-user' not in json.dumps(preview)
            assert not agent.call('proxies.list') and not front.targets
            csv_preview = agent.call('proxies.previewImport', {
                'text': 'HOST,1080,USER,"p@ss,https://credential.example"', 'protocol': 'auto'})
            assert csv_preview['rows'][0]['status'] == 'valid'
            assert 'credential.example' not in json.dumps(csv_preview)
            print('PASS mixed-format preview is offline, redacted and does not write the inventory')

            kinds = {}
            for i, (line, expected) in enumerate(zip(lines, ('http', 'socks5', 'socks5')), 1):
                result = agent.call('proxies.checkImport', {**params, 'text': line})
                assert result['ok'] and result['ip'] == '203.0.113.42' and result['kind'] == expected
                assert result['country'] == 'SG' and result['timezone'] == 'Asia/Singapore'
                kinds[str(i)] = result['kind']
            assert not agent.call('proxies.list') and all(h in front.targets for h in hosts)
            print('PASS automatic HTTP, SOCKS5 and mixed-port detection follows the front and preserves the final exit')

            before=len(front.targets)
            started=time.perf_counter()
            with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
                results=list(pool.map(lambda n:agent.call('proxies.checkImport',{**params,'text':lines[1].replace('fixture-user',f'fixture-session-{n}')}),range(10)))
            elapsed=time.perf_counter()-started
            assert all(r['ok'] and r['kind']=='socks5' for r in results)
            connects=len(front.targets)-before
            assert connects<=11, f'Ten same-gateway rows opened {connects} front tunnels (expected <=11)'
            print(f'PASS ten same-gateway rows: {connects} front tunnels; {elapsed:.3f}s; per-row exit/auth not cached')

            before=len(front.targets)
            bad_auth=agent.call('proxies.checkImport',{**params,'text':lines[1].replace('fixture-password','wrong-password')})
            assert not bad_auth['ok'] and bad_auth['error_code']=='socksAuth'
            assert len(front.targets)-before==1, 'Authentication failure triggered a diagnostic redial'
            print('PASS rejected authentication is reported from the original request, without a second tunnel')

            limited = agent.call('proxies.checkImport', {**params, 'text': lines[0], 'checker_url': 'http://check.invalid/limited'})
            assert not limited['ok'] and limited['proxy_ok'] and limited['checker_status']==429 and limited['error_code'] == 'noIp' and '429' in limited['error_detail']
            assert 'fixture-password' not in json.dumps(limited)
            print('PASS checker HTTP 429 is not a dead-proxy verdict and echoed credentials are redacted')

            result = agent.call('proxies.importMany', {**params, 'selected': [1, 2, 3, 4], 'kinds': kinds})
            assert len(result['saved']) == 3 and len(result['skipped']) == 1 and not result['rejected']
            assert 'fixture-password' not in json.dumps(result) and 'fixture-user' not in json.dumps(result)
            repeat = agent.call('proxies.importMany', {**params, 'selected': [1, 2, 3], 'kinds': kinds})
            assert not repeat['saved'] and len(repeat['skipped']) == 3
            distinct = agent.call('proxies.importMany', {**params, 'text': f'http://fixture-user2:fixture-password@{hosts[0]}', 'selected': [1]})
            assert len(distinct['saved']) == 1 and len(agent.call('proxies.list')) == 4
            with contextlib.closing(sqlite3.connect(home / 'fury.db')) as db:
                passwords = [row[0] for row in db.execute('SELECT password FROM proxies')]
                assert passwords and all(p.startswith('fury:v1:') and 'fixture-password' not in p for p in passwords)
            print('PASS selected import skips normalized duplicates, preserves distinct sessions and encrypts credentials')
            saved_id = result['saved'][0]['id']
            # The read-only preview recognizes existing normalized identities locally.
            preview = agent.call('proxies.previewImport', {**params, 'text': f'http://fixture-user:fixture-password@{hosts[0]}'})
            assert preview['rows'][0]['status'] == 'duplicate' and preview['rows'][0]['existing']
            team_preview = agent.call('proxies.previewImport', {**params, 'include_existing': False, 'text': f'http://fixture-user:fixture-password@{hosts[0]}'})
            assert team_preview['rows'][0]['status'] == 'valid'
            print('PASS duplicate preview uses normalized local inventory without leaking local identities into team scope')

            draft = {'text': text, 'prefix': 'fixture draft', 'protocol': 'auto', 'checker': 'quick', 'custom': '', 'selected': [2, 3]}
            agent.call('proxies.draft.set', {'scope': 'local-fixture', 'draft': draft})
            assert agent.call('proxies.draft.get', {'scope': 'local-fixture'}) == draft
            assert agent.call('proxies.draft.get', {'scope': 'team-fixture'}) is None
            with contextlib.closing(sqlite3.connect(home / 'fury.db')) as db:
                raw = db.execute("SELECT value FROM agent_settings WHERE key LIKE 'proxy_draft:%'").fetchone()[0]
                assert raw.startswith('fury:v1:') and 'fixture-password' not in raw
            agent.stop(); agent.start()
            assert agent.call('proxies.draft.get', {'scope': 'local-fixture'}) == draft
            agent.call('proxies.draft.clear', {'scope': 'local-fixture'})
            assert agent.call('proxies.draft.get', {'scope': 'local-fixture'}) is None
            print('PASS encrypted partial drafts survive agent restart, retain selection, isolate scope and clear explicitly')

            checked = agent.call('proxies.check', {'url': '', 'id': saved_id, 'checker_url': 'http://check.invalid/json'})
            assert checked['ok']
            def saved_proxy():
                return next(p for p in agent.call('proxies.list') if p['id'] == saved_id)
            last = saved_proxy()['last_check']
            assert last['ok'] and last['checked_at'] and last['ip'] == '203.0.113.42'
            assert 'front_signature' not in last and 'fixture-password' not in json.dumps(last)
            # An edited unsaved URL passing a saved ID must not update its cached identity.
            agent.call('proxies.check', {'url': f'http://fixture-user:wrong-password@{hosts[0]}', 'id': saved_id, 'checker_url': 'http://check.invalid/json'})
            assert saved_proxy()['last_check']['checked_at'] == last['checked_at']
            agent.call('network.front_proxy.set', {**config, 'password': 'wrong'})
            assert saved_proxy()['last_check']['route_changed']
            agent.call('network.front_proxy.set', config)
            print('PASS latest observations persist safely, detect front changes and reject unsaved-form result pollution')

            persona = next(p for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            profile = {'id': '', 'project_id': None, 'name': 'Proxy guard fixture', 'notes': '', 'tags': [], 'status': '',
                'persona_id': persona['id'], 'fp_seed': 17, 'proxy_id': saved_id, 'timezone': None, 'languages': None,
                'overrides': {}, 'start_urls': [], 'allow_no_proxy': False, 'last_opened_at': None}
            profile['id'] = agent.call('profiles.upsert', profile)['id']
            agent.call('proxies.delete', {'id': saved_id}, error=True, code='ux.deleteProtected')
            assert any(p['id'] == saved_id for p in agent.call('proxies.list'))
            assert next(p for p in agent.call('profiles.list') if p['id'] == profile['id'])['proxy_id'] == saved_id
            agent.call('profiles.upsert', {**profile, 'proxy_id': None})
            assert any(p['id'] == saved_id for p in agent.call('proxies.list'))
            print('PASS deleting an assigned proxy is blocked at IPC; explicit reassignment preserves both records')
            agent.call('profiles.upsert', profile)
            agent.call('profiles.upsert', {**profile, 'proxy_id': '', 'proxy': None})
            assert next(p for p in agent.call('profiles.list') if p['id'] == profile['id'])['proxy'] is None
            print('PASS bulk unbind accepts its existing empty-ID contract and retains the saved proxy')
            deleted = agent.call('proxies.upsert', {**saved_proxy(), 'id': '', 'name': 'Disposable deleted proxy'})['id']
            agent.call('proxies.delete', {'id': deleted})
            agent.call('profiles.upsert', {**profile, 'proxy_id': deleted}, error=True, code='ux.proxyRemoved')
            assert next(p for p in agent.call('profiles.list') if p['id'] == profile['id'])['proxy_id'] is None
            print('PASS a stale binding selection is rejected after another action deletes the proxy')


            before = sum(len(s.targets) for s in exits)
            agent.call('network.front_proxy.set', {**config, 'password': 'wrong'})
            failed = agent.call('proxies.checkImport', {**params, 'text': f'http://fixture-user:fixture-password@{hosts[0]}'})
            assert not failed['ok'] and sum(len(s.targets) for s in exits) == before
            agent.call('network.front_proxy.set', config)
            print('PASS a front authentication failure contacts no exit and never falls back to direct')

            before=len(front.targets)
            started=time.perf_counter()
            timeout=agent.call('proxies.checkImport',{**params,'text':lines[1],
                'protocol':'socks5','checker_url':'http://check.invalid/slow'})
            elapsed=time.perf_counter()-started
            assert not timeout['ok'] and timeout['proxy_ok'] and timeout['error_code']=='timeout'
            assert 5<elapsed<7.5 and len(front.targets)-before==1
            print(f'PASS a connected but hanging checker returns within {elapsed:.2f}s without a diagnostic redial')

            if args.desktop:
                measured = agent.call('proxies.check', {'id': saved_id, 'url': '', 'checker_url': 'http://check.invalid/jp'})
                assert measured['ok'] and measured['country'] == 'JP'
                fixture = home / 'ui-list.txt'
                fixture.write_text('\n'.join([f'http://ui-user:fixture-password@{hosts[0]}',
                                              f'{hosts[1]}:ui-user:fixture-password',
                                              f'http://ui-user:fixture-password@{hosts[0]}', 'bad-input']), encoding='utf-8')
                with socket.socket() as listener:
                    listener.bind(('127.0.0.1', 0))
                    cdp_port = listener.getsockname()[1]
                ui_env = agent.env.copy()
                ui_env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = f'--remote-debugging-port={cdp_port} --remote-debugging-address=127.0.0.1'
                ui_env['WEBVIEW2_USER_DATA_FOLDER'] = str(home / 'webview')
                desktop = subprocess.Popen([str(args.desktop.resolve())], env=ui_env,
                                           stdout=agent.log, stderr=agent.log, creationflags=subprocess.CREATE_NO_WINDOW)
                # The UI tool attaches to this native WebView, not a substitute page.
                env = ui_env.copy()
                env['FURY_FIXTURE_CDP'] = str(cdp_port)
                if args.picker_only:
                    imported = agent.call('proxies.importMany', {'text':fixture.read_text(encoding='utf-8'),
                        'protocol':'auto','selected':[1,2],'kinds':{'1':'http','2':'socks5'},'checker_url':'http://check.invalid/json'})
                    assert len(imported['saved']) == 2
                    for row in imported['saved']:
                        assert agent.call('proxies.check',{'id':row['id'],'url':'','checker_url':'http://check.invalid/json'})['ok']
                    import urllib.request
                    deadline=time.monotonic()+25
                    while time.monotonic()<deadline:
                        assert desktop.poll() is None,'Native picker app exited'
                        try:
                            with urllib.request.urlopen(f'http://127.0.0.1:{cdp_port}/json/version',timeout=1): break
                        except OSError: time.sleep(.2)
                    else: raise AssertionError('Native picker WebView not ready')
                    resize=runpy.run_path(str(Path(__file__).with_name('verify-proxy-session.py')))['window_size']
                    for label,width,height in [('desktop',1280,800),('minimum',900,560)]:
                        resize(desktop.pid,width,height)
                        result=subprocess.run(['node','tools/verify-proxy-batch.mjs','--cdp',str(cdp_port),'--picker-only',label],env=env,timeout=100)
                        assert result.returncode == 0,'Focused native picker acceptance failed'
                        bound=next(p for p in agent.call('profiles.list') if p['id']==profile['id'])
                        assert bound['proxy_id'] and next(p for p in agent.call('proxies.list') if p['id']==bound['proxy_id'])['last_country']=='SG'
                    subprocess.run(['pwsh','-NoProfile','-Command',f'(Get-Process -Id {desktop.pid}).CloseMainWindow() | Out-Null'],
                        capture_output=True,timeout=8,creationflags=subprocess.CREATE_NO_WINDOW)
                    desktop.wait(timeout=15)
                    print('PROXY_PICKER_RUNTIME: PASS (actual native sizes, independent binding readback, isolated fixtures only)')
                    return
                check = subprocess.run(['pwsh', '-NoProfile', '-File', 'tools/verify-proxy-import-ui.ps1',
                                        '-FuryProcessId', str(desktop.pid), '-Fixture', str(fixture),
                                        '-Checker', 'http://check.invalid/json'], env=env, timeout=240)
                assert check.returncode == 0, 'Native UI verifier failed'
                desktop.wait(timeout=30)
                agent.stop(); agent.start()
                # Reuse the exact same encrypted data scope and WebView profile.
                desktop = subprocess.Popen([str(args.desktop.resolve())], env=ui_env,
                    stdout=agent.log, stderr=agent.log, creationflags=subprocess.CREATE_NO_WINDOW)
                check = subprocess.run(['pwsh', '-NoProfile', '-File', 'tools/verify-proxy-import-ui.ps1',
                    '-FuryProcessId', str(desktop.pid), '-Fixture', str(fixture),
                    '-Checker', 'http://check.invalid/json', '-ResumeCloseTest'], env=env, timeout=100)
                assert check.returncode == 0, 'Native restart draft recovery failed'
                desktop.wait(timeout=30)

            print('PROXY_IMPORT_RUNTIME: PASS (isolated local fixtures only)')
        finally:
            if desktop and desktop.poll() is None:
                desktop.terminate()
                desktop.wait(timeout=10)
            agent.stop()

            if desktop and os.name == 'nt':
                helpers['wait_windows_webview_exit'](home / 'webview', desktop.pid)


def protocol_failures(args):
    """No supplier/API traffic: authenticate-only and interrupted handshakes."""
    with helpers['fixture_home']('fury-proxy-protocol-') as root, contextlib.ExitStack() as stack:
        home=Path(root)
        target=stack.enter_context(serve(origin()))
        authenticated=stack.enter_context(serve(exit_proxy({'http'},{'check.invalid:80':target.server_address},hide_unauthenticated=True)))
        endpoint=f'auth.exit.invalid:{authenticated.server_address[1]}'
        class Interrupted(socketserver.BaseRequestHandler):
            def handle(self):
                self.request.settimeout(2)
                try:self.request.recv(4096)
                except OSError:return
                if self.server.silent:time.sleep(7)
        broken=stack.enter_context(serve(Server(('127.0.0.1',0),Interrupted)));broken.silent=False
        silent=stack.enter_context(serve(Server(('127.0.0.1',0),Interrupted)));silent.silent=True
        broken_name=f'closed.exit.invalid:{broken.server_address[1]}'
        silent_name=f'silent.exit.invalid:{silent.server_address[1]}'
        routes={endpoint:authenticated.server_address,broken_name:broken.server_address,silent_name:silent.server_address}
        front=stack.enter_context(serve(helpers['proxy']('front-user','front-password',routes)))
        agent=Agent(args.agent.resolve(),args.core.resolve() if args.core else home/'missing-core.exe',home)
        desktop=None
        try:
            agent.start()
            config=dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='front-user',password='front-password',clear_auth=False)
            agent.call('network.front_proxy.set',config)
            line=f'{endpoint}:fixture-user:fixture-password'
            params=dict(text=line,protocol='auto',checker_url='http://check.invalid/json')
            checked=agent.call('proxies.checkImport',params)
            assert checked['ok'] and checked['kind']=='http','The gateway works with its actual credentials'
            saved=agent.call('proxies.importMany',params)
            assert len(saved['saved'])==1 and not saved['rejected'],'Automatic import must identify the same authentication-only HTTP gateway without a preceding check override'
            assert saved['saved'][0]['kind']=='http'
            assert authenticated.targets==['check.invalid:80','check.invalid:80'],'Import handshakes use the selected checker target without sending a checker GET'
            print('PASS authentication-only automatic import through the configured front; no unauthenticated invalid-target prerequisite')
            for kind in ('http','socks5'):
                interrupted=agent.call('proxies.checkImport',dict(text=f'{kind}://fixture-user:fixture-password@{broken_name}',protocol='auto',checker_url='http://check.invalid/json'))
                assert not interrupted['ok'] and interrupted['error_code']=='handshakeClosed', 'EOF is not evidence of a different protocol'
                assert interrupted['kind']==kind and not interrupted.get('suggested_kind')
            timed=agent.call('proxies.checkImport',dict(text=f'socks5://fixture-user:fixture-password@{silent_name}',protocol='auto',checker_url='http://check.invalid/json'))
            assert not timed['ok'] and timed['error_code']=='timeout' and timed['kind']=='socks5'
            print('PASS HTTP/SOCKS early close and silent timeout preserve selected protocol and never suggest changing it')
            count=len(front.targets)
            rejected=agent.call('proxies.importMany',dict(text='\n'.join(f'{broken_name}:fixture-session-{i}:fixture-password' for i in range(10)),protocol='auto',checker_url='http://check.invalid/json'))
            assert len(rejected['rejected'])==10 and not rejected['saved']
            assert {row['code'] for row in rejected['rejected']}=={'handshakeClosed'}
            assert len(front.targets)-count<=3,'Same-gateway ten-row import must not repeat a failed protocol sweep per row'
            before=len(front.targets)
            explicit=agent.call('proxies.importMany',dict(text=f'socks5://fixture-user:fixture-password@{broken_name}',protocol='auto',checker_url='http://check.invalid/json'))
            assert len(explicit['saved'])==1 and len(front.targets)==before,'Explicit imports do not demand a health or protocol probe'
            agent.call('network.front_proxy.set',{**config,'password':'wrong'})
            blocked=agent.call('proxies.importMany',dict(text=f'{endpoint}:fixture-user2:fixture-password',protocol='auto',checker_url='http://check.invalid/json'))
            assert len(blocked['rejected'])==1 and blocked['rejected'][0]['code']=='frontProxy'
            assert len(front.targets)==before,'A front failure must not contact an exit or fall back direct'
            agent.call('network.front_proxy.set',config)
            print('PROXY_PROTOCOL_FAILURES: PASS (authentication-aware import, bounded gateway work, timeout/close classification, explicit import independence and no-direct fallback)')
            if args.desktop:
                fixture=home/'protocol-ui.json'
                fixture.write_text(json.dumps(dict(
                    closed='\n'.join(f'{broken_name}:fixture-session-{i}:fixture-password' for i in range(10)),
                    silent='\n'.join(f'socks5://fixture-session-{i}:fixture-password@{silent_name}' for i in range(10)),
                    valid=f'{endpoint}:fixture-user2:fixture-password',
                    validNew=f'{endpoint}:ui-user:fixture-password')),encoding='utf-8')
                with socket.socket() as listener:listener.bind(('127.0.0.1',0));port=listener.getsockname()[1]
                env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'WEBVIEW2_USER_DATA_FOLDER':str(home/'webview'),
                    'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':f'--remote-debugging-port={port}'}
                desktop=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=agent.log,stderr=agent.log,creationflags=subprocess.CREATE_NO_WINDOW)
                import urllib.request
                end=time.monotonic()+25
                while time.monotonic()<end:
                    assert desktop.poll() is None,'Protocol fixture desktop remains running'
                    try:
                        with urllib.request.urlopen(f'http://127.0.0.1:{port}/json/version',timeout=1):break
                    except OSError:time.sleep(.2)
                else:raise AssertionError('Protocol fixture WebView readiness')
                runpy.run_path(str(Path(__file__).with_name('verify-proxy-session.py')))['window_size'](desktop.pid,900,560)
                subprocess.run(['node','tools/verify-proxy-batch.mjs','--cdp',str(port),'--protocol-failures',str(fixture)],check=True,timeout=150)
                records=agent.call('proxies.list')
                assert len(records)==4,'Only the intended local successful imports were saved'
                assert sum(row['host']=='auth.exit.invalid' for row in records)==3
                print('PASS protocol native readback: successful rows persisted independently; rejected rows never saved')
        finally:
            if desktop and desktop.poll() is None:
                subprocess.run(['pwsh','-NoProfile','-Command',f'(Get-Process -Id {desktop.pid}).CloseMainWindow() | Out-Null'],capture_output=True,timeout=8,creationflags=subprocess.CREATE_NO_WINDOW)
                try:desktop.wait(timeout=10)
                except subprocess.TimeoutExpired:desktop.terminate();desktop.wait(timeout=5)
            agent.stop()
            if desktop:helpers['wait_windows_webview_exit'](home/'webview',desktop.pid)


def active_benchmark(args):
    """Explicit performance diagnosis; rows arrive via stdin, never a file/log."""
    rows=json.load(sys.stdin)['rows'][:2]
    user_home=Path(os.environ['APPDATA'])/'Fury'
    user=Agent(Path('.'),Path('.'),user_home)
    front=user.call('network.front_proxy.get')
    assert front['enabled'] and not front['has_password'] and not front['username'], 'Benchmark expects the existing unauthenticated local front'
    with tempfile.TemporaryDirectory(prefix='fury-proxy-check-') as root:
        home=Path(root)
        source=user_home/'geo/dbip-city-lite.mmdb'
        assert source.is_file(), 'Installed city database is required for this benchmark'
        (home/'geo').mkdir()
        # Same-volume hard link: reuse the 127 MB database, do not copy it.
        os.link(source,home/'geo/dbip-city-lite.mmdb')
        agent=Agent(args.agent.resolve(),home/'missing-core.exe',home)
        agent.env.pop('FURY_IP_CHECK',None)
        try:
            agent.start()
            agent.call('network.front_proxy.set',{k:front[k] for k in ('enabled','kind','host','port')})
            for n,line in enumerate(rows,1):
                started=time.perf_counter()
                result=agent.call('proxies.checkImport',{'text':line,'protocol':'auto','checker_url':'quick'})
                print(json.dumps({'row':n,'elapsed_ms':round((time.perf_counter()-started)*1000),
                    'ok':result.get('ok'),'has_ip':bool(result.get('ip')),'kind':result.get('kind'),
                    'country':result.get('country'),'region':result.get('region'),'city':result.get('city'),
                    'timezone':result.get('timezone'),'geo_source':result.get('geo_source'),
                    'protocol_cached':result.get('protocol_cached'),'code':result.get('error_code')}))
            assert not agent.call('proxies.list'), 'Benchmark must not save records'
        finally:
            agent.stop()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', type=Path, required=True)
    parser.add_argument('--desktop', type=Path)
    parser.add_argument('--picker-only',action='store_true',help='Run the shared native saved-proxy picker journey at actual desktop/minimum sizes')
    parser.add_argument('--protocol-failures',action='store_true',help='Exercise automatic import and interrupted-handshake regressions with local fixtures')
    parser.add_argument('--core', type=Path, help='Reuse an installed core for representative native layout checks; no profile is launched')
    parser.add_argument('--active-stdin',action='store_true',help='Diagnose up to two current UI rows from stdin without saving them')
    args=parser.parse_args()
    active_benchmark(args) if args.active_stdin else protocol_failures(args) if args.protocol_failures else run(args)
