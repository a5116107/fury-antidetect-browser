#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""AG02 actual team authority and encrypted native Firefox data handoff."""
import concurrent.futures
import contextlib
import hashlib
import json
from pathlib import Path
import runpy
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
                cdp=True, headless=True)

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
            stop(first, peer)
            assert all(not agent.call('profiles.list') for agent in agents), 'Team runs do not populate either local inventory'
            print('GECKO_TEAM_RECOVERY: PASS (revoke during actual lookup; lost lease closes without publishing; original local session retained and recovered; subsequent encrypted handoff; peer preserved)', flush=True)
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
