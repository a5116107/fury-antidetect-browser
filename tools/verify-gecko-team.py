#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""AG02/AG14 actual Firefox team authority, encrypted handoff and next-start Cookies."""
import concurrent.futures
import contextlib
import hashlib
import json
from pathlib import Path
import runpy
import sqlite3
import time
import uuid

HERE = Path(__file__).resolve().parent
HELPERS = runpy.run_path(str(HERE / 'verify-front-proxy.py'))
WS = runpy.run_path(str(HERE.parent / 'core/verify/cdp.py'))['WS']
WAIT = runpy.run_path(str(HERE / 'verify-backup.py'))['wait']


def verify(api, owner, member, home, base, args):
    """Reuse the caller's disposable real PostgreSQL/server and enrolled actors."""
    token = owner['token']
    version = json.loads((args.gecko_root / 'manifest.json').read_text(encoding='utf-8'))['version']
    project = api('POST', '/v1/projects', token, dict(name='Native Firefox team'))['id']
    full = ['view', 'launch', 'export_cookies', 'reveal_secrets', 'manage_site_data']
    agents = []
    leases = []
    realm = home / 'gt'
    realm.mkdir()
    with contextlib.ExitStack() as stack:
        origin = stack.enter_context(HELPERS['serve'](HELPERS['origin']('203.0.113.42')))
        exit_proxy = stack.enter_context(HELPERS['serve'](HELPERS['proxy'](
            'exit-user', 'exit-secret', {'check.invalid:80': origin.server_address})))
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
                languages=['en-US'], proxy_id=proxy, overrides=dict(core_version=version)))['id']
            return dict(id=identifier, project_id=None, name=name, notes='', tags=[], status='',
                persona_id='win11-rtx4060-1920x1080', fp_seed=int('0123456789abcdef', 16),
                proxy_id=proxy, proxy=dict(id=proxy, name='Gecko pinned exit', kind='http', host='127.0.0.1',
                    port=exit_proxy.server_address[1], username='exit-user', password='exit-secret'),
                timezone='Etc/UTC', languages=['en-US'], overrides=dict(core_version=version),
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
                has_pending_cookies=held.get('has_pending_cookies', False), cdp=True, headless=True)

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
            assert result['type'] == 'success', 'Ordinary team content script succeeds'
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

        try:
            for name in ('a', 'b'):
                local = realm / name
                local.mkdir()
                stack.enter_context(HELPERS['fixture_core'](local, args.gecko_root))
                agent = HELPERS['Agent'](args.agent.resolve(), args.core.resolve(), local)
                agents.append(agent)
                agent.start()
                agent.call('network.front_proxy.set', dict(enabled=True, kind='http', host='127.0.0.1',
                    port=front.server_address[1], username='fixture-user', password='fixture-secret'))
            first, second = agents
            permissions(full)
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
            (second.home / 'profiles' / identifier / 'MarionetteActivePort').write_bytes(original_peer_port)
            opened, _ = launch(second, member['token'])
            assert (second.home / 'profiles' / identifier / 'MarionetteActivePort').read_bytes() != original_peer_port
            data(opened, expected='GECKO_OWNER_AUTH')
            peer_unchanged()
            data(opened, 'GECKO_MEMBER_AUTH')
            stop(second)
            opened, _ = launch(first, token)
            data(opened, expected='GECKO_MEMBER_AUTH')
            stop(first)
            peer_unchanged()
            print('GECKO_TEAM_ENCRYPTED_HANDOFF: PASS (independent Agents/vaults; owner/member/owner exact page, auth Cookie, LocalStorage and IndexedDB; new own endpoint; wrong key preserves data; encrypted stored bundles; peer retained)', flush=True)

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
            opened, _ = launch(second, member['token'])
            data(opened, expected='GECKO_UNSYNCED_AUTH')
            stop(second)
            opened, _ = launch(first, token)
            data(opened, expected='GECKO_UNSYNCED_AUTH')
            stop(first)
            peer_unchanged()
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
                canonical = lambda cookies: sorted(json.dumps(cookie, sort_keys=True) for cookie in cookies)
                assert canonical(actual) == canonical(expected), 'Selected container/CHIPS writes and all unselected native fields survive'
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
                cookies = [{**selection[0], 'domain': f'{kind}-{index // 100}.invalid',
                    'name': f'{prefix}{index}', 'value': f'{kind.upper()}_PRIVATE_{index}',
                    'expires': int(time.time()) + 3600} for index in range(1000)]
                staged = queue(second, member['token'], prepare(cookies, range(1, len(cookies) + 1)))['pending']
                held = lease(token)

                def progress(actor=token, cancel=False, request_id=staged['version']):
                    return first.call('profile.cookies.cancel' if cancel else 'profile.cookies.status',
                        dict(id=identifier, server=dict(url=base, token=actor), request_id=request_id))

                try:
                    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                        pending = pool.submit(first.call, 'profile.launch', {**request(token, held), 'cdp': False}, True, 'cp.needsReview')

                        def first_write():
                            state = progress()
                            assert not pending.done(), 'The actual team import must reach a cancellable phase'
                            operation = state.get('operation', {})
                            if not (operation.get('can_cancel') and operation.get('stage') == 'exchanging'):
                                return False
                            database = first.home / 'profiles' / identifier / 'cookies.sqlite'
                            with contextlib.closing(sqlite3.connect(database.as_uri() + '?mode=ro', uri=True, timeout=.1)) as db:
                                count = db.execute('SELECT count(*) FROM moz_cookies WHERE name GLOB ?', (prefix + '*',)).fetchone()[0]
                            return count > 0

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
                    permissions(full)
                review = inspect()
                outcome = review['outcome']
                assert review['state'] == 'needs_review' and review['version'] == staged['version']
                reasons = ('cancelled', 'ck.cancelled') if kind == 'cancel' else ('access_changed', 'ck.accessChanged')
                assert outcome['reason'] in reasons, 'The receipt must report the actual interruption, not a capacity or transport error'
                assert outcome['applied'] + outcome['failed'] + outcome['not_run'] == len(cookies)
                assert 0 < outcome['applied'] < len(cookies) and outcome['not_run'] > 0
                assert identifier not in first.call('status')['running'] and progress()['active'] is False
                release(token, target, held)
                second.stop()
                second.start()
                held = lease(member['token'])
                second.call('profile.launch', request(member['token'], held), error=True, code='cp.needsReview')
                release(member['token'], target, held)
                assert inspect()['outcome'] == outcome, 'Restart cannot reinterpret or replay an interrupted outcome'
                clear(review)
                opened, _ = launch(second, member['token'])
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
    assert all(not agent.home.joinpath('core-versions', version).exists() for agent in agents)
    print('GECKO_TEAM_CLEANUP: PASS (own browsers/Agents/links stopped; caller reclaims ephemeral PostgreSQL, vaults and data; installed core retained)', flush=True)
