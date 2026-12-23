#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""AG02/AG14 actual Firefox team authority, encrypted handoff and next-start Cookies."""
import base64
import concurrent.futures
import contextlib
import hashlib
import http.client
from http.cookies import SimpleCookie
import io
import json
import os
from pathlib import Path
import queue
import runpy
import sqlite3
import subprocess
import threading
import time
import uuid
import zipfile
import urllib.parse
import urllib.request

HERE = Path(__file__).resolve().parent
HELPERS = runpy.run_path(str(HERE / 'verify-front-proxy.py'))
WS = runpy.run_path(str(HERE.parent / 'core/verify/cdp.py'))['WS']
WAIT = runpy.run_path(str(HERE / 'verify-backup.py'))['wait']
TEAM_FILL_TEST = 'commands::team_autofill_contract_tests::team_fill_consumes_one_sealed_password_through_the_native_agent_bridge'


@contextlib.contextmanager
def credential_consumer(executable, agent, base, actor, locks):
    """Call the real Tauri commands without opening or automating a window."""
    process = reader = None
    completed = False
    pending = queue.Queue()
    with (agent.home / 'credential-consumer.log').open('wb') as log:
        try:
            process = subprocess.Popen([str(executable), '--exact', TEAM_FILL_TEST, '--nocapture'],
                env={**agent.env, 'FURY_TEST_TEAM_FILL_RUNTIME': '1'}, stdin=subprocess.PIPE,
                stdout=subprocess.PIPE, stderr=log, creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
            def read():
                try:
                    for line in process.stdout:
                        _, marker, body = line.partition(b'FURY_TEAM_FILL_RESPONSE ')
                        if marker:
                            pending.put(body)
                finally:
                    pending.put(None)
            reader = threading.Thread(target=read, name='credential-consumer-reader')
            reader.start()
            def request(value):
                HELPERS['write_all'](process.stdin, (json.dumps(value) + '\n').encode())
                process.stdin.flush()
                raw = pending.get(timeout=45)
                assert raw is not None, 'The windowless native credential consumer exited before its reply'
                return json.loads(raw)
            ready = request(dict(server=base, token=actor, locks=locks))
            assert ready == dict(ok=dict(ready=True)), 'The real native command state is ready'
            def call(action, *, code=None, status=None, **fields):
                response = request(dict(action=action, **fields))
                if code is not None or status is not None:
                    assert 'err' in response, 'Expected the native team command to reject this action'
                    if code is not None:
                        assert response['err']['code'] == code, 'Native team rejection must identify the expected boundary'
                    if status is not None:
                        assert response['err']['status'] == status, 'Native team rejection must preserve the service status'
                    return response['err']
                assert 'ok' in response, 'The native team command rejected the fixture action: ' + str(response.get('err'))
                return response['ok']
            yield call
            completed = True
        finally:
            if process:
                with contextlib.suppress(BrokenPipeError):
                    process.stdin.close()
                try:
                    process.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    process.terminate()
                    process.wait(timeout=5)
                    raise AssertionError('The owned native credential consumer did not exit on EOF') from None
                finally:
                    process.stdout.close()
                    if reader:
                        reader.join(timeout=5)
                        assert not reader.is_alive(), 'The consumer pipe reader exits with its child'
                if completed:
                    assert process.returncode == 0, 'The owned native credential consumer test failed; inspect its fixture-only stderr'


def assert_cookie_records(actual, expected):
    """Compare the complete native records, not a lossy name/value projection."""
    canonical = lambda cookies: sorted(json.dumps(cookie, sort_keys=True) for cookie in cookies)
    assert canonical(actual) == canonical(expected), 'Every native identity, value, lifetime and security field is retained'


def profile_snapshot(directory):
    """Read every retained entry, including long Windows paths and dead links."""
    root = Path(directory).resolve()
    if os.name == 'nt':
        raw = str(root)
        if not raw.startswith('\\\\?\\'):
            root = Path('\\\\?\\UNC\\' + raw[2:] if raw.startswith('\\\\') else '\\\\?\\' + raw)
    result = {}
    for path in sorted(root.rglob('*')):
        relative = path.relative_to(root).as_posix()
        if path.is_symlink():
            result[relative] = ['symlink', os.readlink(path)]
        elif path.is_dir():
            result[relative] = 'directory'
        else:
            with path.open('rb') as source:
                result[relative] = [os.fstat(source.fileno()).st_size, hashlib.file_digest(source, 'sha256').hexdigest()]
    return result


def pending_cookie_count(database, prefix):
    """A read-only witness may briefly contend with Gecko's real writer."""
    try:
        with contextlib.closing(sqlite3.connect(database.as_uri() + '?mode=ro', uri=True, timeout=.1)) as db:
            return db.execute('SELECT count(*) FROM moz_cookies WHERE name GLOB ?', (prefix + '*',)).fetchone()[0]
    except sqlite3.OperationalError as error:
        if (getattr(error, 'sqlite_errorcode', 0) & 0xff) not in (sqlite3.SQLITE_BUSY, sqlite3.SQLITE_LOCKED):
            raise
        return None


def native_bidi_endpoint(home, identifier):
    """Discover only this fixture profile's bounded loopback BiDi marker."""
    profile = home / 'profiles' / identifier
    assert profile.resolve().is_relative_to(home.resolve())
    raw = (profile / 'WebDriverBiDiServer.json').read_bytes()
    assert len(raw) <= 1024
    endpoint = json.loads(raw)
    assert endpoint['ws_host'] == '127.0.0.1' and type(endpoint['ws_port']) is int and 0 < endpoint['ws_port'] < 65536
    return f"ws://127.0.0.1:{endpoint['ws_port']}/session"


def verify(api, owner, member, home, base, args):
    """Reuse the caller's disposable real PostgreSQL/server and enrolled actors."""
    token = owner['token']
    core_version = json.loads((args.gecko_root / 'manifest.json').read_text(encoding='utf-8'))['version']
    project = api('POST', '/v1/projects', token, dict(name='Native Firefox team'))['id']
    full = ['view', 'launch', 'export_cookies', 'reveal_secrets', 'manage_site_data', 'edit_profile']
    agents = []
    leases = []
    realm = home / 'gt'
    realm.mkdir()
    credential_fixture = runpy.run_path(str(HERE / 'verify-mcp.py')) if getattr(args, 'credential_fill_consumer', None) else None
    with contextlib.ExitStack() as stack:
        if credential_fixture and os.name != 'nt':
            linux = runpy.run_path(str(HERE / 'verify-linux.py'))
            keyring_log = (home / 'team-credential-keyring.log').open('wb')
            stack.callback(keyring_log.close)
            keyring = linux['start_secret_service'](keyring_log)
            stack.callback(linux['stop_secret_service'], keyring)
        origin = HELPERS['origin']('203.0.113.42')
        class PendingWitness(origin.RequestHandlerClass):
            def do_GET(self):
                kind = getattr(self.server, 'pending_witness', None)
                if kind and self.path == '/pending-write-witness/' + kind:
                    self.server.pending_witness_reads += 1
                    jar = SimpleCookie(self.headers.get('Cookie', ''))
                    self.server.pending_write_observed |= any(name.startswith('team_' + kind + '_') for name in jar)
                    self.send_response(204)
                    self.send_header('Content-Length', '0')
                    self.end_headers()
                    return
                if kind and self.path.startswith('/browse'):
                    self.server.pending_witness_pages += 1
                    # A real same-origin request observes in-memory Cookies without
                    # taking over the private importer's single BiDi session.
                    body = ("<!doctype html><title>Fury two-hop verified</title><h1>Local proxy chain verified</h1><script>"
                        "setInterval(()=>fetch('/pending-write-witness/" + kind + "',{credentials:'same-origin',cache:'no-store'}),25)</script>").encode()
                    self.send_response(200)
                    self.send_header('Content-Type', 'text/html')
                    self.send_header('Content-Length', str(len(body)))
                    self.send_header('Cache-Control', 'no-store')
                    self.end_headers()
                    with contextlib.suppress(OSError):
                        self.wfile.write(body)
                    return
                super().do_GET()
        origin.RequestHandlerClass = PendingWitness
        stack.enter_context(HELPERS['serve'](origin))
        exit_routes = {'check.invalid:80': origin.server_address, 'addons.mozilla.org:443': ('addons.mozilla.org',443)}
        if getattr(args, 'credential_fill_consumer', None):
            witness = urllib.parse.urlsplit(stack.enter_context(credential_fixture['origin']()))
            exit_routes.update({host + ':80': (witness.hostname, witness.port) for host in ('mcp.forms.invalid', 'mcp.peer.invalid')})
        exit_proxy = stack.enter_context(HELPERS['serve'](HELPERS['proxy']('exit-user', 'exit-secret', exit_routes)))
        address = f'127.0.0.1:{exit_proxy.server_address[1]}'
        front = stack.enter_context(HELPERS['serve'](HELPERS['proxy'](
            'fixture-user', 'fixture-secret', {address: exit_proxy.server_address})))
        proxy = api('POST', '/v1/proxies', token, dict(name='Gecko pinned exit', kind='http',
            host='127.0.0.1', port=exit_proxy.server_address[1], credentials_enc='01' * 60, wrapped_dek='02' * 60))['id']

        def permissions(names):
            api('POST', f'/v1/projects/{project}/grants', token,
                dict(user_id=member['user_id'], permissions=names, expires_at=None))

        def create(name):
            identifier = api('POST', f'/v1/projects/{project}/profiles', token, dict(name=name,
                persona_id='win11-rtx4060-1920x1080', fp_seed='0123456789abcdef', timezone='Etc/UTC',
                languages=['en-US'], proxy_id=proxy, overrides=dict(core_version=core_version)))['id']
            return dict(id=identifier, project_id=None, name=name, notes='', tags=[], status='',
                persona_id='win11-rtx4060-1920x1080', fp_seed=int('0123456789abcdef', 16),
                proxy_id=proxy, proxy=dict(id=proxy, name='Gecko pinned exit', kind='http', host='127.0.0.1',
                    port=exit_proxy.server_address[1], username='exit-user', password='exit-secret'),
                timezone='Etc/UTC', languages=['en-US'], overrides=dict(core_version=core_version),
                start_urls=[], allow_no_proxy=False, last_opened_at=None)

        target = create('Firefox shared login')
        peer = create('Independent Firefox peer')
        identifier = target['id']

        def lease(actor, profile=target, force=False):
            held = api('POST', f'/v1/profiles/{profile["id"]}/lock', actor,
                dict(machine_id=str(uuid.uuid4()), machine_name='Native Gecko fixture', force=force))
            leases.append((actor, profile['id'], held['lock_token']))
            return held

        def release(actor, profile, held):
            api('POST', f'/v1/profiles/{profile["id"]}/unlock', actor, dict(lock_token=held['lock_token']))

        def request(actor, held, profile=target, key='01' * 32):
            return dict(id=profile['id'], profile=profile, server=dict(url=base, token=actor),
                lock_token=held['lock_token'], profile_key=key, key_generation=held['spec'].get('key_generation'),
                has_pending_cookies=held.get('has_pending_cookies', False), cdp=True,
                headless=not getattr(args, 'gecko_headed', False))

        def launch(agent, actor, profile=target, key='01' * 32):
            held = lease(actor, profile)
            return agent.call('profile.launch', request(actor, held, profile, key)), held

        @contextlib.contextmanager
        def wire(opened):
            with contextlib.closing(WS(opened['bidi_endpoint'], timeout=15)) as client:
                client.call('session.new', dict(capabilities={}))
                try:
                    yield client
                finally:
                    client.call('session.end')

        def evaluate(client, page, expression):
            result = client.call('script.evaluate', dict(expression=expression, target=dict(context=page), awaitPromise=True))
            assert result['type'] == 'success', 'Ordinary team content script failed: ' + str(result.get('exceptionDetails', {}).get('text', 'no exception detail'))
            return result['result'].get('value')

        def data(opened, value=None, expected=None, profile=target):
            url = f'http://check.invalid/browse/team/{profile["id"]}'
            with wire(opened) as client:
                pages = client.call('browsingContext.getTree')['contexts']
                if value is None or pages[0]['url'] == url:
                    assert len(pages) == 1 and pages[0]['url'] == url, 'Only the exact shared business tab restores'
                page = pages[0]['context']
                if pages[0]['url'] != url:
                    client.call('browsingContext.navigate', dict(context=page, url=url, wait='complete'))
                if value is not None:
                    client.call('storage.setCookie', dict(cookie=dict(name='team_auth', value=dict(type='string', value=value),
                        domain='check.invalid', path='/', secure=False, httpOnly=True, expiry=int(time.time()) + 3600)))
                    expression = '''(async()=>{const v=VALUE;localStorage.setItem('team_state',v);
const db=await new Promise((resolve,reject)=>{const r=indexedDB.open('team-state',1);r.onupgradeneeded=()=>r.result.createObjectStore('state');r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error)});
await new Promise((resolve,reject)=>{const t=db.transaction('state','readwrite');t.objectStore('state').put(v,'login');t.oncomplete=resolve;t.onerror=()=>reject(t.error)});db.close();return true})()'''.replace('VALUE', json.dumps(value))
                    assert evaluate(client, page, expression) is True
                def ready():
                    try:
                        return evaluate(client,page,"document.readyState === 'complete' && location.href === "+json.dumps(url)) is True
                    except (AssertionError,KeyError):
                        return False
                WAIT(ready,'Actual restored team document finishes loading',15)
                expression = '''(async()=>{const db=await new Promise((resolve,reject)=>{const r=indexedDB.open('team-state',1);r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error)});
const v=await new Promise((resolve,reject)=>{const r=db.transaction('state').objectStore('state').get('login');r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error)});db.close();return JSON.stringify([localStorage.getItem('team_state'),v])})()'''
                assert json.loads(evaluate(client, page, expression)) == [expected or value] * 2
                cookies = client.call('storage.getCookies')['cookies']
                assert next(row['value']['value'] for row in cookies if row['name'] == 'team_auth') == (expected or value)

        def stop(agent, profile=target, uploaded=True):
            result = agent.call('profile.stop', dict(id=profile['id']))
            assert result['stopped'] and result['forced'] is False
            if uploaded:
                assert result['uploaded_version'] >= 1, 'Normal close publishes an encrypted version'
            return result

        def storage_snapshot(agent):
            root = agent.home / 'profiles' / identifier / 'storage'
            result = {}
            for path in sorted(root.rglob('*')):
                relative = path.relative_to(root).as_posix()
                if path.is_dir():
                    result[relative] = 'directory'
                elif path.is_file():
                    value = [path.stat().st_size, hashlib.sha256(path.read_bytes()).hexdigest()]
                    if path.suffix != '.sqlite':
                        result[relative] = value
                        continue
                    try:
                        with contextlib.closing(sqlite3.connect(path.as_uri() + '?mode=ro', uri=True, timeout=0)) as database:
                            tables = database.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").fetchall()
                            if ('object_store',) in tables:
                                tables = database.execute('SELECT name FROM object_store ORDER BY name').fetchall()
                    except sqlite3.OperationalError as error:
                        tables = str(error)
                    result[relative] = [*value, tables]
            return result

        try:
            for name in ('a', 'b'):
                local = realm / name
                local.mkdir()
                stack.enter_context(HELPERS['fixture_core'](local, args.gecko_root))
                agent = HELPERS['Agent'](args.agent.resolve(), args.core.resolve(), local)
                agents.append(agent)
                agent.start()
                if credential_fixture and os.name != 'nt':
                    assert agent.call('vault.retry')['available'], 'The private Linux Secret Service must unlock this fixture Agent vault'
                agent.call('network.front_proxy.set', dict(enabled=True, kind='http', host='127.0.0.1',
                    port=front.server_address[1], username='fixture-user', password='fixture-secret'))
            first, second = agents
            permissions(full)
            if credential_fixture:
                password = credential_fixture['CREDENTIAL_PASSWORD']
                url = 'http://mcp.forms.invalid'
                events = credential_fixture['CREDENTIAL_EVENTS']
                with credential_consumer(args.credential_fill_consumer, first, base, token, {}) as owner_native:
                    for engine, version in (('chromium', '158.0.8127.89'), ('firefox', core_version)):
                        events.clear()
                        trial = create('Native team password ' + engine)
                        trial['overrides'] = dict(core_version=version)
                        trial['start_urls'] = [url + '/credential-product']
                        api('PATCH', f'/v1/profiles/{trial["id"]}', token, {key: trial[key] for key in
                            ('name', 'notes', 'tags', 'status', 'timezone', 'languages', 'proxy_id', 'overrides', 'start_urls')})
                        saved = dict(id='', profile_id=trial['id'], label='Synthetic team account', site=url,
                            username='synthetic-team-user', password=password, totp=None, notes='fixture')
                        saved['id'] = owner_native('save', credential=saved)['id']
                        # Launch retains the original Gecko qualification: restrictive
                        # autofill-only startup is not enabled by this live-rights test.
                        permissions(full)
                        _, held = launch(second, member['token'], trial)
                        with credential_consumer(args.credential_fill_consumer, second, base, member['token'],
                                {trial['id']: held['lock_token']}) as member_native:
                            permissions(['view', 'launch'])
                            def metadata():
                                rows = member_native('list', profile_id=trial['id'])
                                row = next(row for row in rows if row['id'] == saved['id'])
                                assert row['autofill_only'] and row['password'] is None and row['username'] is None and row['totp'] is None
                                assert not {'payload_enc', 'wrapped_dek'}.intersection(row)
                                return {key: row[key] for key in ('id', 'revision', 'site')}
                            current = metadata()
                            def page():
                                return second.call('page.read', dict(id=trial['id']))
                            def click(label):
                                snapshot = page()
                                element = next(row['n'] for row in snapshot['elements'] if row['label'] == label)
                                return second.call('page.click', dict(id=trial['id'], element=element))
                            def load():
                                second.call('page.navigate', dict(id=trial['id'], url=url + '/credential-product'))
                                WAIT(lambda: any(row['label'] == 'Focus password' for row in page()['elements']), 'Actual credential witness document', 15)
                                click('Focus password')
                            def inspect():
                                before = len(events)
                                click('Inspect credential state')
                                observed = WAIT(lambda: next((row for row in events[before:] if row['kind'] == 'inspect'), None), 'Independent team website event witness', 10)
                                assert observed['submits'] == observed['messages'] == observed['setterCalls'] == 0
                                assert observed['isolated'] and observed['otherEmpty']
                                return observed
                            def prepare():
                                tabs = member_native('fill', request=dict(id=trial['id'], command=dict(action='tabs')))
                                target = next(tab for tab in tabs['tabs'] if tab['url'] == url + '/credential-product')
                                context = dict(id=trial['id'], tab_id=target['id'], expected_run_id=tabs['run_id'], team_credential=current)
                                preview = member_native('fill', request={**context, 'command': dict(action='prepare', credential_id=saved['id'])})
                                assert preview['status'] == 'pending' and preview['origin'] == url and preview['frame'] == 'top'
                                assert password not in json.dumps(preview)
                                return context, preview
                            def use(context, preview, **expected):
                                request = {**context, 'command': dict(action='use', grant_id=preview['grant_id'], request_id=str(uuid.uuid4()), confirmed=True)}
                                return member_native('fill', request=request, **expected), request
                            load()
                            context, preview = prepare()
                            no_consent = {**context, 'command': dict(action='use', grant_id=preview['grant_id'], request_id=str(uuid.uuid4()), confirmed=False)}
                            member_native('fill', request=no_consent, code='cred.fillArguments')
                            filled, use_request = use(context, preview)
                            assert filled['status'] == 'filled' and password not in json.dumps(filled)
                            member_native('fill', request=use_request, code='cred.fillSpent')
                            observed = inspect()
                            assert observed['matches'] and observed['inputs'] == observed['changes'] == 1
                            for label in ('Replace password', 'Other'):
                                load(); context, preview = prepare()
                                click(label)
                                rejected, _ = use(context, preview)
                                assert rejected['status'] == 'rejected'
                                observed = inspect()
                                assert observed['empty'] and observed['inputs'] == observed['changes'] == 0
                            load(); context, preview = prepare()
                            load()
                            rejected, _ = use(context, preview)
                            assert rejected['status'] == 'rejected' and inspect()['empty']
                            load(); context, preview = prepare()
                            revoke = {**context, 'command': dict(action='revoke', grant_id=preview['grant_id'])}
                            assert member_native('fill', request=revoke)['status'] == 'revoked'
                            use(context, preview, code='cred.fillSpent')
                            assert inspect()['empty']
                            load(); context, preview = prepare()
                            owner_native('save', credential=saved)
                            use(context, preview, status=409)
                            assert inspect()['empty']
                            current = metadata()
                            load(); context, preview = prepare()
                            permissions(['view'])
                            use(context, preview, status=403)
                            permissions(['view', 'launch'])
                            use(context, preview, code='cred.fillSpent')
                            assert inspect()['empty']
                            load(); context, preview = prepare()
                            recovered, _ = use(context, preview)
                            assert recovered['status'] == 'filled'
                            observed = inspect()
                            assert observed['matches'] and observed['inputs'] == observed['changes'] == 1
                            load(); context, preview = prepare()
                            replacement = lease(token, trial, force=True)
                            try:
                                use(context, preview, status=409)
                                assert inspect()['empty']
                                assert trial['id'] in second.call('status')['running'], 'Lost credential authority does not close the browser'
                                second.call('profile.stop', dict(id=trial['id']), error=True, not_code='ck.cleanupFailed')
                            finally:
                                release(token, trial, replacement)
                            runtime = (second.home / 'runtime.log').read_text(encoding='utf-8', errors='replace')
                            assert password not in runtime and 'synthetic-team-user' not in runtime
                            assert second.call('credentials.list', dict(profile_id=trial['id'])) == [], 'Team filling creates no local credential copy'
                        print(f'CREDENTIAL_FILL_TEAM_{engine.upper()}: PASS (real PG/service/Tauri save-list-prepare-use/decryption/Agent/headless core; metadata-only member; explicit confirmation; exact once input/change and zero submit/message/page setter; revision/node/focus/document/revoke/regrant/lost-lease fences; no local credential copy)', flush=True)
                        permissions(full)
                return
            if getattr(args, 'credential_tabs_only', False):
                for engine, version in (('CHROMIUM', '158.0.8127.89'), ('FIREFOX', core_version)):
                    trial = create('Credential tabs ' + engine)
                    trial['overrides'] = dict(core_version=version)
                    trial['start_urls'] = ['http://check.invalid/browse/credential-tabs']
                    api('PATCH', f'/v1/profiles/{trial["id"]}', token, {key: trial[key] for key in
                        ('name', 'notes', 'tags', 'status', 'timezone', 'languages', 'proxy_id', 'overrides', 'start_urls')})
                    launch(second, member['token'], trial)
                    def listing():
                        return second.call('credentials.fill', dict(id=trial['id'], command=dict(action='tabs')))
                    def website_tabs():
                        value = listing()
                        return value if any(tab['url'] == trial['start_urls'][0] for tab in value['tabs']) else None
                    tabs = WAIT(website_tabs, 'Actual team credential website tab', 20)
                    assert tabs['engine'] == engine.lower() and uuid.UUID(tabs['run_id'])
                    assert all(set(tab) == {'id', 'title', 'url'} for tab in tabs['tabs']), 'Only public target metadata leaves the credential path'
                    second.call('page.tabs', dict(id=trial['id'], command=dict(action='list')), error=True, code='page.localOnly')
                    permissions(['view'])
                    second.call('credentials.fill', dict(id=trial['id'], command=dict(action='tabs')), error=True, code='ck.accessChanged')
                    assert trial['id'] in second.call('status')['running'], 'Revoked metadata reads do not close the existing browser'
                    permissions(full)
                    restored = listing()
                    assert restored['run_id'] == tabs['run_id'] and restored['tabs'] == tabs['tabs'], 'Regrant reads the same untouched run and pages'
                    replacement = lease(token, trial, force=True)
                    try:
                        second.call('credentials.fill', dict(id=trial['id'], command=dict(action='tabs')), error=True, code='ck.accessChanged')
                        second.call('profile.stop', dict(id=trial['id']), error=True, not_code='ck.cleanupFailed')
                        assert trial['id'] not in second.call('status')['running'], 'The existing stop path closes the test run after lease loss'
                    finally:
                        release(token, trial, replacement)
                    print(f'CREDENTIAL_TABS_TEAM_{engine}: PASS (actual headless core/Agent/server/PG; public website metadata; current revoke/regrant and lost-lease fences; generic team tab management still denied)', flush=True)
                return
            held = lease(member['token'])
            canary = second.home / 'profiles' / identifier / 'retained-fixture'
            canary.parent.mkdir(parents=True)
            canary.write_bytes(b'RETAINED TEAM RECOVERY DATA')
            for names in (['view', 'launch'], ['view', 'launch', 'export_cookies'], ['view', 'launch', 'reveal_secrets']):
                permissions(names)
                before = len(exit_proxy.targets)
                second.call('profile.launch', {**request(member['token'], held), 'cdp': False,
                    'restrictions': dict(deny_cdp=False, lock_devtools=False, lock_data_export=False, autofill_only=False, wipe_on_exit=False)},
                    error=True, code='core.teamUnsupported')
                assert len(exit_proxy.targets) == before and canary.read_bytes() == b'RETAINED TEAM RECOVERY DATA'
                assert identifier not in second.call('status')['running']
            permissions(full)
            second.call('profile.launch', request(token, held), error=True, code='ck.accessChanged')
            permissions(['view'])
            second.call('profile.launch', {**request(member['token'], held), 'cdp': False}, error=True, code='ck.accessChanged')
            permissions(full)
            replacement = lease(token, force=True)
            second.call('profile.launch', request(member['token'], held), error=True, code='ck.accessChanged')
            release(token, target, replacement)
            print('GECKO_TEAM_AUTHORITY: PASS (current grant/actor/exact lease; unsupported sensitive restrictions rejected before network/data writes; caller flags ignored; revoke and force-lock fenced)', flush=True)

            peer_opened, _ = launch(first, token, peer, '02' * 32)
            data(peer_opened, 'GECKO_PEER_AUTH', profile=peer)
            peer_marker = first.home / 'profiles' / peer['id'] / 'MarionetteActivePort'
            original_peer_port = peer_marker.read_bytes()

            def peer_unchanged():
                assert peer['id'] in first.call('status')['running']
                assert peer_marker.read_bytes() == original_peer_port
                data(peer_opened, expected='GECKO_PEER_AUTH', profile=peer)

            opened, _ = launch(first, token)
            data(opened, 'GECKO_OWNER_AUTH')
            stop(first)
            source_storage = storage_snapshot(first)
            peer_unchanged()
            blobs = [file for file in (home / 'bundles').rglob('*') if file.is_file()]
            contents = [file.read_bytes() for file in blobs]
            assert any(body.startswith(b'FURY-BN1') for body in contents), 'Actual team bundle backing store'
            assert all(b'GECKO_OWNER_AUTH' not in body for body in contents)
            before = hashlib.sha256(canary.read_bytes()).digest()
            held = lease(member['token'])
            second.call('profile.launch', request(member['token'], held, key='03' * 32), error=True)
            assert hashlib.sha256(canary.read_bytes()).digest() == before
            assert identifier not in second.call('status')['running']
            for marker in ('MarionetteActivePort', 'WebDriverBiDiServer.json'):
                assert not (second.home / 'profiles' / identifier / marker).exists(), 'Runtime endpoints never arrive in the encrypted bundle'
            release(member['token'], target, held)
            held = lease(member['token'])
            second.call('extensions.list', {**request(member['token'], held), 'profile_id': identifier})
            restored_storage = storage_snapshot(second)
            if restored_storage != source_storage:
                print('GECKO_TEAM_STORAGE_SOURCE: ' + json.dumps(source_storage), flush=True)
                print('GECKO_TEAM_STORAGE_PULLED: ' + json.dumps(restored_storage), flush=True)
            assert restored_storage == source_storage, 'Closed encrypted pull retains storage bytes, SQLite object stores and empty directories'
            print('GECKO_TEAM_STORAGE_TRANSFER: PASS (exact closed storage file hashes, object stores and directories)', flush=True)
            (second.home / 'profiles' / identifier / 'MarionetteActivePort').write_bytes(original_peer_port)
            opened, _ = launch(second, member['token'])
            assert (second.home / 'profiles' / identifier / 'MarionetteActivePort').read_bytes() != original_peer_port
            try:
                data(opened, expected='GECKO_OWNER_AUTH')
            except BaseException:
                print('GECKO_TEAM_STORAGE_SOURCE: ' + json.dumps(source_storage), flush=True)
                print('GECKO_TEAM_STORAGE_RESTORED: ' + json.dumps(storage_snapshot(second)), flush=True)
                raise
            peer_unchanged()
            data(opened, 'GECKO_MEMBER_AUTH')
            stop(second)
            opened, _ = launch(first, token)
            data(opened, expected='GECKO_MEMBER_AUTH')
            stop(first)
            peer_unchanged()
            print('GECKO_TEAM_ENCRYPTED_HANDOFF: PASS (independent Agents/vaults; owner/member/owner exact page, auth Cookie, LocalStorage and IndexedDB; new own endpoint; wrong key preserves data; encrypted stored bundles; peer retained)', flush=True)

            if getattr(args,'gecko_extension_xpi',None):
                archive = base64.b64encode(args.gecko_extension_xpi.read_bytes()).decode()
                source = dict(package_b64=archive)

                def extension(agent, actor, method, payload=None, error=False, code=None, key='01'*32):
                    held = lease(actor)
                    params = {**request(actor,held,key=key), 'profile_id':identifier, **(payload or {})}
                    return agent.call(method,params,error=error,code=code)

                def reviewed(agent,actor):
                    review = extension(agent,actor,'extensions.preview',source)
                    assert review['package']['sha256'] == hashlib.sha256(args.gecko_extension_xpi.read_bytes()).hexdigest()
                    return {**source,'sha256':review['package']['sha256'],'expected_revision':review['expected_revision'],'ack':True},review['package']['id']

                def version():
                    return next(profile['current_version'] for profile in api('GET',f'/v1/projects/{project}/profiles',token) if profile['id']==identifier)

                # The service must recheck after the streaming body, not merely at request start.
                for kind in ('revoke','lease','session'):
                    held = lease(member['token'])
                    actor = api('POST','/v1/auth/login',body=dict(email='member@example.test',password='fixture-password-strong-enough'))['token'] if kind=='session' else member['token']
                    query = urllib.request.Request(f'{base}/v1/profiles/{identifier}/bundle',headers={'Authorization':f"Bearer {member['token']}"})
                    with urllib.request.urlopen(query,timeout=20) as response:
                        encrypted = response.read()
                        wrapped = response.headers['x-fury-wrapped-key']
                        bundle_version = response.headers['x-fury-version']
                    address = urllib.parse.urlsplit(base)
                    connection = http.client.HTTPConnection(address.hostname,address.port,timeout=20)
                    connection.putrequest('POST',f'/v1/profiles/{identifier}/bundle')
                    for key,value in {'Authorization':f'Bearer {actor}','Content-Length':str(len(encrypted)),
                        'x-fury-sha256':hashlib.sha256(encrypted).hexdigest(),'x-fury-wrapped-key':wrapped,
                        'x-fury-base-version':bundle_version,'x-fury-key-generation':str(held['spec']['key_generation']),
                        'x-fury-lock-token':held['lock_token'],'x-fury-data-action':'extensions_manage'}.items():
                        connection.putheader(key,value)
                    connection.endheaders()
                    halfway = len(encrypted)//2
                    connection.send(encrypted[:halfway])
                    WAIT(lambda:list((home/'bundles'/identifier).glob('.incoming-*')),'Real upload consumes its first half',10)
                    replacement = None
                    if kind=='revoke':
                        permissions([right for right in full if right!='edit_profile'])
                    elif kind=='session':
                        api('DELETE',f'/v1/sessions/{hashlib.sha256(actor.encode()).hexdigest()[:8]}',token)
                    else:
                        replacement = lease(token,force=True)
                    try:
                        connection.send(encrypted[halfway:])
                        response = connection.getresponse()
                        expected = {'revoke':403,'lease':409,'session':401}[kind]
                        assert response.status == expected, f'{kind}: expected {expected}, received {response.status}'
                        response.read()
                        assert version()==int(bundle_version)
                    finally:
                        connection.close()
                        permissions(full)
                        release(token if replacement else member['token'],target,replacement or held)
                print('GECKO_TEAM_EXTENSION_UPLOAD: PASS (real streaming encrypted body; edit revoked, exact lease replaced or login session revoked after first half; service refuses commit and retains previous version)',flush=True)

                before_version = version()
                plan, addon = reviewed(first,token)
                assert version()==before_version and identifier not in first.call('status')['running']
                assert extension(second,member['token'],'extensions.list')==[]
                assert not first.call('profiles.list') and not second.call('profiles.list')
                permissions([right for right in full if right!='edit_profile'])
                extension(second,member['token'],'extensions.install',plan,error=True,code='ck.accessChanged')
                permissions(full)
                for missing in ('server','profile','profile_key','lock_token','key_generation'):
                    held = lease(member['token'])
                    bad = {**request(member['token'],held),'profile_id':identifier,**plan}
                    del bad[missing]
                    second.call('extensions.install',bad,error=True,code='ck.accessChanged')
                    release(member['token'],target,held)
                held = lease(member['token'])
                replacement = lease(token,force=True)
                second.call('extensions.install',{**request(member['token'],held),'profile_id':identifier,**plan},error=True,code='ck.accessChanged')
                release(token,target,replacement)
                extension(second,member['token'],'extensions.preview',source,error=True,key='03'*32)
                assert version()==before_version
                installed = extension(first,token,'extensions.install',plan)
                assert installed['id']==addon and version()==before_version+1
                assert all(b'webextensions' not in file.read_bytes() and b'GECKO_MEMBER_AUTH' not in file.read_bytes()
                    for file in (home/'bundles').rglob('*.bundle'))
                peer_unchanged()
                # A native signature failure must preserve both the old XPI and remote session.
                temporary = io.BytesIO()
                with zipfile.ZipFile(io.BytesIO(args.gecko_extension_xpi.read_bytes())) as original, zipfile.ZipFile(temporary,'w') as changed:
                    for entry in original.infolist():
                        body = original.read(entry.filename)
                        if entry.filename=='manifest.json':
                            manifest = json.loads(body)
                            manifest['version']='99.0'
                            body = json.dumps(manifest).encode()
                        changed.writestr(entry,body)
                bad_source = dict(package_b64=base64.b64encode(temporary.getvalue()).decode())
                bad_review = extension(first,token,'extensions.preview',bad_source)
                before_failure = version()
                extension(first,token,'extensions.install',{**bad_source,'ack':True,'sha256':bad_review['package']['sha256'],
                    'expected_revision':bad_review['expected_revision']},error=True,code='ext.xpiRejected')
                assert version()==before_failure and hashlib.sha256((first.home/'profiles'/identifier/'extensions'/f'{addon}.xpi').read_bytes()).hexdigest()==plan['sha256']
                extension(first,token,'extensions.preview',source,error=True,code='ext.xpiRecovery')
                opened,_ = launch(first,token)
                data(opened,expected='GECKO_MEMBER_AUTH')
                stop(first)

                inventory = extension(second,member['token'],'extensions.list')
                assert any(item['id']==addon for item in inventory)
                second.call('extensions.list',dict(profile_id=identifier),error=True,code='ck.accessChanged')
                assert not second.call('extensions.list_all',dict(team=[dict(id=identifier,name='Caller supplied team')])), 'Raw global lookup cannot read a cached team Firefox inventory'
                second.stop();second.start()
                opened,active = launch(second,member['token'])
                data(opened,expected='GECKO_MEMBER_AUTH')
                running_inventory = dict(profile_id=identifier,server=dict(url=base,token=member['token']))
                assert any(item['id']==addon for item in second.call('extensions.list',running_inventory))
                for right in ('export_cookies','reveal_secrets'):
                    permissions([permission for permission in full if permission!=right])
                    second.call('extensions.list',running_inventory,error=True,code='core.teamUnsupported')
                permissions(['view'])
                second.call('extensions.list',running_inventory,error=True,code='ck.accessChanged')
                permissions(full)
                assert any(item['id']==addon for item in second.call('extensions.list',running_inventory))
                second.call('extensions.remove',{**request(member['token'],active),'profile_id':identifier,'id':addon},error=True,code='ext.restartHint')
                api('POST',f'/v1/profiles/{identifier}/data-access',member['token'],dict(action='launch',lock_token=active['lock_token']))
                stop(second)
                # A colleague's normal close invalidates an already reviewed package.
                extension(first,token,'extensions.install',plan,error=True,code='ext.xpiChanged')
                fresh,_ = reviewed(first,token)
                held = lease(member['token'])
                permissions(['view'])
                second.call('extensions.remove',{**request(member['token'],held),'profile_id':identifier,'id':addon},error=True,code='ck.accessChanged')
                release(member['token'],target,held)
                permissions(full)
                extension(second,member['token'],'extensions.remove',dict(id=addon))
                assert extension(first,token,'extensions.list')==[]
                assert not (first.home/'profiles'/identifier/'extensions'/f'{addon}.xpi').exists(),'Remote uninstall removes the old client archive'
                opened,_ = launch(first,token)
                assert first.call('extensions.list',dict(profile_id=identifier,server=dict(url=base,token=token)))==[],'A normal launch cannot resurrect a remote uninstall'
                data(opened,expected='GECKO_MEMBER_AUTH')
                stop(first)
                # The former review is still stale after uninstall and another encrypted version.
                extension(first,token,'extensions.install',fresh,error=True,code='ext.xpiChanged')
                remote = extension(first,token,'extensions.preview',dict(store_id='clearurls'))
                assert remote['source'].startswith('https://addons.mozilla.org/') and remote['package_b64']
                reviewed_remote = dict(package_b64=remote['package_b64'],ack=True,sha256=remote['package']['sha256'],expected_revision=remote['expected_revision'])
                store_requests = exit_proxy.targets.count('addons.mozilla.org:443')
                extension(first,token,'extensions.install',reviewed_remote)
                assert exit_proxy.targets.count('addons.mozilla.org:443')==store_requests,'Confirm uses exact reviewed AMO bytes'
                assert any(item['id']==remote['package']['id'] for item in extension(second,member['token'],'extensions.list'))
                extension(second,member['token'],'extensions.remove',dict(id=remote['package']['id']))
                assert extension(first,token,'extensions.list')==[]
                for agent in (first,second):
                    assert not list((agent.home/'profiles'/identifier/'extensions').glob('*.xpi')),'Both clients have no deleted native package bytes'
                opened,_=launch(first,token)
                assert first.call('extensions.list',dict(profile_id=identifier,server=dict(url=base,token=token)))==[]
                data(opened,expected='GECKO_MEMBER_AUTH')
                stop(first)
                peer_unchanged()
                assert all(identifier not in agent.call('status')['running'] and not agent.call('profiles.list') for agent in agents)
                print('GECKO_TEAM_EXTENSIONS: PASS (signed preview/cancel has no spawn/upload; current edit permission, complete context, exact lease and key; native permanent install; independent member pull/newAgent/reopen; normal close invalidates old review; current-authority remove; encrypted handoff; Cookie/LocalStorage/IndexedDB/business tab/peer preserved; no local team rows)',flush=True)

            held = lease(member['token'])
            origin.check_delay = 2
            count = len(exit_proxy.targets)
            try:
                with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                    pending = pool.submit(second.call, 'profile.launch', request(member['token'], held), True, 'ck.accessChanged')
                    WAIT(lambda: len(exit_proxy.targets) > count, 'Team launch reaches its real exit lookup', 10)
                    permissions(['view'])
                    pending.result(timeout=15)
            finally:
                origin.check_delay = 0
                permissions(full)
                release(member['token'], target, held)
            assert identifier not in second.call('status')['running']
            peer_unchanged()
            opened, held = launch(second, member['token'])
            data(opened, expected='GECKO_MEMBER_AUTH')
            data(opened, 'GECKO_UNSYNCED_AUTH')
            replacement = lease(token, force=True)
            try:
                second.call('profile.stop', dict(id=identifier), error=True)
                assert identifier not in second.call('status')['running']
                assert (second.home / 'profiles' / identifier / 'cookies.sqlite').is_file()
            finally:
                release(token, target, replacement)
            # Recovery metadata is a preservation fence, including cache-hit
            # pulls: malformed does not mean the local session was uploaded.
            root = second.home / 'profiles' / identifier
            marker = root.with_suffix('.unsynced.json')
            held_path = root.with_suffix('.version')
            recovery = marker.read_bytes()
            local_version = held_path.read_bytes()
            assert json.loads(recovery)['base_version'] == int(local_version)

            original_session = profile_snapshot(root)
            remote_version = next(profile['current_version'] for profile in
                api('GET', f'/v1/projects/{project}/profiles', token) if profile['id'] == identifier)

            def refuse_damaged_recovery():
                before = len(front.targets)
                held = lease(member['token'])
                try:
                    second.call('profile.launch', request(member['token'], held), error=True,
                        code='core.sessionRecoveryInvalid')
                    assert identifier not in second.call('status')['running']
                finally:
                    release(member['token'], target, held)
                for method, payload in [('extensions.list', {}), *([('extensions.preview', source)]
                        if getattr(args, 'gecko_extension_xpi', None) else [])]:
                    held = lease(member['token'])
                    try:
                        second.call(method, {**request(member['token'], held), 'profile_id': identifier, **payload},
                            error=True, code='core.sessionRecoveryInvalid')
                    finally:
                        release(member['token'], target, held)
                assert len(front.targets) == before, 'Damaged recovery never reaches the environment exit'
                assert profile_snapshot(root) == original_session, 'Rejected operations keep every original profile byte and directory'
                assert next(profile['current_version'] for profile in api('GET',
                    f'/v1/projects/{project}/profiles', token) if profile['id'] == identifier) == remote_version
                peer_unchanged()

            try:
                for held_value in (local_version, None, b'0'):
                    if held_value is None:
                        held_path.unlink()
                    else:
                        held_path.write_bytes(held_value)
                    marker.write_bytes(b'{"base_version":')
                    refuse_damaged_recovery()
                    assert marker.read_bytes() == b'{"base_version":'
                    assert (held_path.read_bytes() if held_path.exists() else None) == held_value
                held_path.write_bytes(local_version)
                for damaged in (b'', b'null', b'{"base_version":-1,"since":"SECRET"}',
                        b'{"base_version":7,"since":"SECRET"}' + b' ' * 4096):
                    marker.write_bytes(damaged)
                    refuse_damaged_recovery()
                    assert marker.read_bytes() == damaged
                marker.unlink()
                marker.mkdir()
                try:
                    refuse_damaged_recovery()
                    assert marker.is_dir()
                finally:
                    marker.rmdir()
            finally:
                marker.write_bytes(recovery)
                held_path.write_bytes(local_version)
            held = lease(member['token'])
            try:
                second.call('extensions.list', {**request(member['token'], held), 'profile_id': identifier},
                    error=True, code='ext.xpiRecovery')
            finally:
                release(member['token'], target, held)
            assert marker.read_bytes() == recovery and profile_snapshot(root) == original_session
            opened, _ = launch(second, member['token'])
            data(opened, expected='GECKO_UNSYNCED_AUTH')
            stop(second)
            opened, _ = launch(first, token)
            data(opened, expected='GECKO_UNSYNCED_AUTH')
            stop(first)
            peer_unchanged()
            assert not marker.exists(), 'Normal recovery uploads and retires only the repaired marker'
            # When a colleague also uploaded, repairing metadata must preserve
            # both histories whole rather than blending their browser stores.
            opened, _ = launch(second, member['token'])
            data(opened, 'GECKO_CONFLICT_LOCAL_AUTH')
            replacement = lease(token, force=True)
            try:
                second.call('profile.stop', dict(id=identifier), error=True)
                opened = first.call('profile.launch', request(token, replacement))
                data(opened, expected='GECKO_UNSYNCED_AUTH')
                data(opened, 'GECKO_CONFLICT_REMOTE_AUTH')
                stop(first)
            finally:
                release(token, target, replacement)
            recovery = marker.read_bytes()
            local_version = held_path.read_bytes()
            original_session = profile_snapshot(root)
            remote_version = next(profile['current_version'] for profile in
                api('GET', f'/v1/projects/{project}/profiles', token) if profile['id'] == identifier)
            assert remote_version > json.loads(recovery)['base_version']
            previous_asides = set(root.parent.glob(identifier + '.unsent-*'))
            try:
                marker.write_bytes(b'{"base_version":')
                refuse_damaged_recovery()
                assert marker.read_bytes() == b'{"base_version":'
                assert set(root.parent.glob(identifier + '.unsent-*')) == previous_asides
            finally:
                marker.write_bytes(recovery)
            opened, _ = launch(second, member['token'])
            data(opened, expected='GECKO_CONFLICT_REMOTE_AUTH')
            asides = set(root.parent.glob(identifier + '.unsent-*')) - previous_asides
            assert len(asides) == 1 and profile_snapshot(asides.pop()) == original_session, 'Diverged local session is kept whole, byte-for-byte'
            stop(second)
            opened, _ = launch(first, token)
            data(opened, expected='GECKO_CONFLICT_REMOTE_AUTH')
            # Restore the original business fixture for the unchanged pending
            # Cookie and interruption acceptance that follows this check.
            data(opened, 'GECKO_UNSYNCED_AUTH')
            stop(first)
            peer_unchanged()
            assert not marker.exists()
            print('GECKO_TEAM_RECOVERY_MARKER: PASS (malformed/empty/negative/oversize/non-file; current/missing/stale held version; launch and closed extension refusal keep exact data; trusted repair; same-version keep and changed-version whole-copy recovery; real encrypted handoff; peer preserved)', flush=True)
            print('GECKO_TEAM_RECOVERY: PASS (revoke during actual lookup; lost lease closes without publishing; original local session retained and recovered; subsequent encrypted handoff; peer preserved)', flush=True)

            def queue(agent, actor, operation, key='01' * 32, code=None):
                context = api('GET', f'/v1/profiles/{identifier}/pending-cookies', token)
                return agent.call('profile.cookies.pending', dict(id=identifier, server=dict(url=base, token=actor),
                    profile_key=key, key_generation=context['key_generation'], request_id=str(uuid.uuid4()),
                    operation=operation), error=code is not None, code=code)

            def inspect(agent=first, actor=token, key='01' * 32):
                return queue(agent, actor, dict(action='inspect'), key)['pending']

            def clear(record):
                return queue(first, token, dict(action='cancel', version=record['version']))['pending']

            native = dict(type='gecko', storeId='firefox-default', firstPartyDomain='')
            selection = [dict(name='team_pending', value='GECKO_PENDING_DEFAULT_SECRET', domain='check.invalid',
                path='/', partition=native),
                dict(name='team_pending', value='GECKO_PENDING_FPI_SECRET', domain='check.invalid', path='/',
                secure=True, partition={**native, 'firstPartyDomain': 'first.invalid'}),
                dict(name='never_selected', value='GECKO_PENDING_UNSELECTED_SECRET', domain='other.invalid', path='/')]

            def prepare(cookies=selection, selected=(1, 2)):
                source = dict(text=json.dumps(cookies), target='')
                preview = queue(second, member['token'], dict(action='preview', input=source))
                assert preview['ready'] == list(range(1, len(cookies) + 1))
                masked = json.dumps(preview)
                assert not any(cookie['value'] in masked for cookie in cookies)
                return dict(action='stage', input=source, token=preview['token'], selected=list(selected), ack=True)

            before = list(front.targets)
            command = prepare()
            queue(second, member['token'], {**command, 'ack': False}, code='cp.confirmRequired')
            staged = queue(second, member['token'], command)['pending']
            assert staged['state'] == 'queued' and staged['total'] == 2
            assert inspect()['version'] == staged['version'] and 'GECKO_PENDING_' not in json.dumps(inspect())
            assert inspect(key='03' * 32)['outcome']['reason'] == 'cp.unreadable'
            assert front.targets == before and identifier not in second.call('status')['running'], 'Offline team queue never opens or probes the browser'
            clear(staged)
            staged = queue(second, member['token'], prepare())['pending']
            permissions([right for right in full if right != 'manage_site_data'])
            denied = inspect()
            assert denied['state'] == 'needs_review' and denied['outcome']['reason'] == 'ck.accessChanged'
            held = lease(token)
            first.call('profile.launch', request(token, held), error=True, code='cp.needsReview')
            release(token, target, held)
            assert identifier not in first.call('status')['running']
            permissions(full)
            clear(denied)
            staged = queue(second, member['token'], prepare())['pending']
            second.stop()
            second.start()
            assert inspect(second, member['token'])['version'] == staged['version']
            held = lease(token)
            opened = first.call('profile.launch', {**request(token, held), 'cdp': False})
            assert 'ws_endpoint' not in opened and 'debug_port' not in opened, 'Pending native bridge remains private'
            completed = inspect()
            assert completed['state'] == 'applied' and completed['version'] == staged['version']
            assert completed['outcome']['applied'] == 2 and completed['outcome']['failed'] == completed['outcome']['not_run'] == 0

            def manage(agent, actor, operation):
                return agent.call('profile.cookies.manage', dict(id=identifier, server=dict(url=base, token=actor),
                    request_id=str(uuid.uuid4()), operation=operation))

            def records(agent, actor):
                result = manage(agent, actor, dict(action='list', reveal=True))
                assert result['engine'] == 'gecko' and result['complete']
                return result['records']

            def check_selection(rows, default='GECKO_PENDING_DEFAULT_SECRET'):
                actual = sorted((row['cookie']['partition']['firstPartyDomain'], row['cookie']['value'])
                    for row in rows if row['cookie']['name'] == 'team_pending')
                assert actual == [('', default), ('first.invalid', 'GECKO_PENDING_FPI_SECRET')], 'Exact native first-party identities survive team handoff'
                assert all(row['cookie'].get('expires') is None for row in rows if row['cookie']['name'] == 'team_pending'), 'Session Cookies keep their original lifetime'
                assert next(row['cookie']['secure'] for row in rows if row['cookie']['name'] == 'team_pending' and row['cookie']['partition']['firstPartyDomain']), 'Secure session Cookie keeps its security flag'
                assert not any(row['cookie']['name'] == 'never_selected' for row in rows)
                assert next(row['cookie']['value'] for row in rows if row['cookie']['name'] == 'team_auth') == 'GECKO_UNSYNCED_AUTH'

            rows = records(first, token)
            check_selection(rows)
            row = next(row for row in rows if row['cookie']['name'] == 'team_pending' and not row['cookie']['partition']['firstPartyDomain'])
            assert manage(first, token, dict(action='update', id=row['id'], revision=row['revision'],
                cookie={**row['cookie'], 'value': 'GECKO_PENDING_LATER_EDIT'}))['state'] == 'applied'
            stop(first)
            opened, _ = launch(second, member['token'])
            check_selection(records(second, member['token']), 'GECKO_PENDING_LATER_EDIT')
            data(opened, expected='GECKO_UNSYNCED_AUTH')
            assert inspect()['version'] == staged['version'] and inspect()['state'] == 'applied', 'A later startup never replays over subsequent edits'
            stop(second)
            peer_unchanged()

            opened, _ = launch(first, token)
            with wire(opened) as client:
                container = client.call('browser.createUserContext')['userContext']
                for context in ('default', container):
                    for index, top in enumerate((None, 'https://top-a.invalid', 'https://top-b.invalid')):
                        partition = dict(type='storageKey', userContext=context)
                        if top:
                            partition['sourceOrigin'] = top
                        cookie = dict(name='team_partition', value=dict(type='string', value=f'PARTITION_PRIVATE_{context}_{index}'),
                            domain='cookie.fixture.invalid', path='/', secure=True)
                        if index == 1:
                            cookie['expiry'] = int(time.time()) + 3600
                        client.call('storage.setCookie', dict(cookie=cookie, partition=partition))
            originals = [row['cookie'] for row in records(first, token) if row['cookie']['name'] == 'team_partition']
            assert len(originals) == 6 and len({row['partition']['storeId'] for row in originals}) == 2
            assert sum('partitionKey' in row for row in originals) == 4
            updates = [{**row, 'value': f'PARTITION_PRIVATE_EDIT_{index}'} for index, row in enumerate(originals)]
            chosen = [index + 1 for index, row in enumerate(originals)
                if (row['partition']['storeId'] == 'firefox-default' and row.get('partitionKey', {}).get('topLevelSite') == 'https://top-a.invalid')
                or (row['partition']['storeId'] != 'firefox-default' and row.get('partitionKey', {}).get('topLevelSite') in (None, 'https://top-b.invalid'))]
            assert len(chosen) == 3
            expected = [updates[index] if index + 1 in chosen else row for index, row in enumerate(originals)]
            stop(first)
            before = list(front.targets)
            staged = queue(second, member['token'], prepare(updates, chosen))['pending']
            assert front.targets == before and staged['total'] == 3
            assert [row['index'] for row in staged['rows']] == chosen
            held = lease(token)
            first.call('profile.launch', {**request(token, held), 'cdp': False})
            assert inspect()['outcome']['applied'] == 3 and inspect()['state'] == 'applied'

            def check_partitions(agent, actor):
                rows = records(agent, actor)
                actual = [row['cookie'] for row in rows if row['cookie']['name'] == 'team_partition']
                assert_cookie_records(actual, expected)
                check_selection(rows, 'GECKO_PENDING_LATER_EDIT')

            check_partitions(first, token)
            stop(first)
            opened, _ = launch(second, member['token'])
            check_partitions(second, member['token'])
            data(opened, expected='GECKO_UNSYNCED_AUTH')
            stop(second)
            peer_unchanged()
            print('GECKO_TEAM_PENDING_PARTITIONS: PASS (six actual default/container/CHIPS identities; three sparse selected writes and three complete peers; session/persistent lifetimes; masked encrypted scope; private one-shot apply; independent member container/data handoff)', flush=True)

            missing = {**selection[0], 'name': 'missing_team_store',
                'partition': {**native, 'storeId': 'firefox-container-4294967294'}}
            failed = queue(second, member['token'], prepare([missing], [1]))['pending']
            held = lease(token)
            first.call('profile.launch', request(token, held), error=True, code='cp.needsReview')
            review = inspect()
            assert review['state'] == 'needs_review' and review['version'] == failed['version']
            assert review['outcome']['applied'] == 0 and identifier not in first.call('status')['running']
            release(token, target, held)
            second.stop()
            second.start()
            held = lease(member['token'])
            second.call('profile.launch', request(member['token'], held), error=True, code='cp.needsReview')
            assert identifier not in second.call('status')['running']
            release(member['token'], target, held)
            clear(review)
            opened, _ = launch(second, member['token'])
            assert not any(row['cookie']['name'] == 'missing_team_store' for row in records(second, member['token']))
            check_partitions(second, member['token'])
            data(opened, expected='GECKO_UNSYNCED_AUTH')
            stop(second)
            peer_unchanged()
            print('GECKO_TEAM_PENDING_MISSING_STORE: PASS (absent container stops with zero applied; submitter restart cannot replay; explicit cancel releases startup; no default-store fallback; exact encrypted original data retained)', flush=True)

            def interrupt_pending(kind):
                prefix = f'team_{kind}_'
                witness_url = 'http://check.invalid/browse/pending-witness/' + kind
                def start_pages(urls):
                    api('PATCH', f'/v1/profiles/{identifier}', token, dict(name=target['name'],
                        timezone=target['timezone'], languages=target['languages'], overrides=target['overrides'],
                        proxy_id=target['proxy_id'], start_urls=urls))
                    target['start_urls'] = urls
                # A configured page is loaded on this startup. A restored inactive
                # tab may stay lazy until after the pending operation completes.
                start_pages([witness_url])
                cookies = [{**selection[0], 'domain': 'check.invalid' if index < 100 else f'{kind}-{index // 100}.invalid',
                    'name': f'{prefix}{index}', 'value': f'{kind.upper()}_PRIVATE_{index}',
                    'expires': int(time.time()) + 3600} for index in range(1000)]
                staged = queue(second, member['token'], prepare(cookies, range(1, len(cookies) + 1)))['pending']
                held = lease(token)
                origin.pending_witness, origin.pending_write_observed = kind, False
                origin.pending_witness_reads = origin.pending_witness_pages = 0

                def progress(actor=token, cancel=False, request_id=staged['version']):
                    return first.call('profile.cookies.cancel' if cancel else 'profile.cookies.status',
                        dict(id=identifier, server=dict(url=base, token=actor), request_id=request_id))

                try:
                    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                        pending = pool.submit(first.call, 'profile.launch', {**request(token, held), 'cdp': False}, True, 'cp.needsReview')

                        def first_write():
                            state = progress()
                            if pending.done():
                                outcome = inspect().get('outcome', {})
                                evidence = {key: outcome.get(key) for key in ('state', 'reason', 'applied', 'failed', 'not_run')}
                                print('GECKO_PENDING_FIRST_WRITE_EVIDENCE', json.dumps(dict(
                                    outcome=evidence, pages=origin.pending_witness_pages, reads=origin.pending_witness_reads)), flush=True)
                                pending.result()
                                raise AssertionError('Import ended before the first-write witness: ' + json.dumps(dict(
                                    outcome=evidence, pages=origin.pending_witness_pages, reads=origin.pending_witness_reads)))
                            operation = state.get('operation', {})
                            if not (operation.get('can_cancel') and operation.get('stage') == 'exchanging'):
                                return False
                            return origin.pending_write_observed

                        WAIT(first_write, 'Team next-start import exposes actual writes under the original cancellable request', 60)
                        if kind == 'cancel':
                            assert progress(member['token'], cancel=True)['active'] is False, 'Another actor cannot cancel the owner request'
                            assert progress(cancel=True, request_id=str(uuid.uuid4()))['active'] is False, 'A stale request cannot cancel this import'
                            assert progress(cancel=True)['operation']['cancel_requested'] is True
                        else:
                            permissions([right for right in full if right != 'manage_site_data'])
                        pending.result(timeout=60)
                    if kind == 'revoke':
                        queue(second, member['token'], dict(action='inspect'), code='ck.accessChanged')
                finally:
                    origin.pending_witness = None
                    permissions(full)
                review = inspect()
                outcome = review['outcome']
                assert review['state'] == 'needs_review' and review['version'] == staged['version']
                reasons = ('cancelled', 'ck.cancelled') if kind == 'cancel' else ('access_changed', 'ck.accessChanged')
                assert outcome['reason'] in reasons, 'The receipt must report the actual interruption, not a capacity or transport error'
                assert outcome['applied'] + outcome['failed'] + outcome['not_run'] == len(cookies)
                assert 0 < outcome['applied'] < len(cookies) and outcome['not_run'] > 0
                assert pending_cookie_count(first.home / 'profiles' / identifier / 'cookies.sqlite', prefix) == outcome['applied'], 'Normal Quit durably flushes the independently witnessed partial writes'
                assert identifier not in first.call('status')['running'] and progress()['active'] is False
                release(token, target, held)
                second.stop()
                second.start()
                held = lease(member['token'])
                second.call('profile.launch', request(member['token'], held), error=True, code='cp.needsReview')
                release(member['token'], target, held)
                assert inspect()['outcome'] == outcome, 'Restart cannot reinterpret or replay an interrupted outcome'
                clear(review)
                start_pages([])
                opened, _ = launch(second, member['token'])
                with wire(opened) as client:
                    pages = client.call('browsingContext.getTree')['contexts']
                    assert any(page['url'] == f'http://check.invalid/browse/team/{identifier}' for page in pages), 'The original business tab remains alongside the owned witness'
                    for page in pages:
                        if page['url'] == witness_url:
                            client.call('browsingContext.close', dict(context=page['context']))
                written = [row['cookie'] for row in records(second, member['token']) if row['cookie']['name'].startswith(prefix)]
                assert len(written) == outcome['applied'], 'Actual encrypted handoff matches the recorded applied count'
                assert all(row['value'] == f"{kind.upper()}_PRIVATE_{row['name'].removeprefix(prefix)}" for row in written)
                check_partitions(second, member['token'])
                data(opened, expected='GECKO_UNSYNCED_AUTH')
                stop(second)
                peer_unchanged()
                print(f"GECKO_TEAM_PENDING_{kind.upper()}: PASS (actual 1000-row startup; first real batch independently observed; applied={outcome['applied']} failed={outcome['failed']} not_run={outcome['not_run']}; exact interruption reason; closed run and released request; restart no replay; independent member actual count equals receipt; original six-key/business data and peer retained)", flush=True)

            interrupt_pending('cancel')
            interrupt_pending('revoke')
            stop(first, peer)
            assert all(not agent.call('profiles.list') for agent in agents), 'Team runs do not populate either local inventory'
            print('GECKO_TEAM_PENDING: PASS (real encrypted shared queue; masked default/FPI selection and wrong-key scope; zero offline proxy/browser; explicit confirmation/cancel; submitter revoke stops owner startup; submitting Agent restart; ordinary private bridge applies once; exact partition and later-edit handoff; original page/LS/IDB/Cookie and peer retained)', flush=True)
        finally:
            for agent in agents:
                with contextlib.suppress(Exception):
                    for running in agent.call('status')['running']:
                        with contextlib.suppress(Exception):
                            agent.call('profile.stop', dict(id=running))
                if agent.log:
                    agent.log.flush()
                source = agent.home / 'runtime.log'
                if source.exists():
                    (HERE.parent / f'dist-win/gecko-team-{agent.home.name}-runtime.log').write_bytes(source.read_bytes())
                agent.stop()
            for actor, profile, held in leases:
                with contextlib.suppress(AssertionError):
                    api('POST', f'/v1/profiles/{profile}/unlock', actor, dict(lock_token=held))
    assert all(not agent.home.joinpath('core-versions', core_version).exists() for agent in agents)
    print('GECKO_TEAM_CLEANUP: PASS (own browsers/Agents/links stopped; caller reclaims ephemeral PostgreSQL, vaults and data; installed core retained)', flush=True)
