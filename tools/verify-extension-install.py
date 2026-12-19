#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual extension package failure/replacement journeys, disposable data only."""
import argparse
import base64
import contextlib
from concurrent.futures import ThreadPoolExecutor
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import shutil
import time
import uuid
import zipfile

HERE = Path(__file__).resolve().parent
IDENTITY = runpy.run_path(str(HERE / 'verify-identity.py'))
HELPERS, WS, WAIT = (IDENTITY[key] for key in ('HELPERS', 'WS', 'WAIT'))


def package(version, key=None):
    manifest = dict(manifest_version=3, name='Extension update fixture', version=version,
                    permissions=['storage'], background=dict(service_worker='worker.js'))
    if key:
        manifest['key'] = key
    return {'manifest.json': json.dumps(manifest).encode(), 'page.html': b'<!doctype html><title>Extension fixture</title>',
            'worker.js': b'chrome.runtime.onInstalled.addListener(() => {});',
            f'version-{version}.txt': b'FIXTURE_RESOURCE'}


def archive(files, compression=zipfile.ZIP_DEFLATED):
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, 'w', compression=compression) as target:
        for name, contents in files.items():
            target.writestr(name, contents)
    return buffer.getvalue()


def qualify_signed_gecko(args):
    """Separate native permanent qualification from Fury's product support."""
    managed = bool(args.manage_gecko_xpi)
    payload = (args.manage_gecko_xpi or args.qualify_gecko_xpi).read_bytes()
    digest = hashlib.sha256(payload).hexdigest()
    assert digest == args.gecko_xpi_sha256, 'Signed fixture must match its independently published digest'
    with zipfile.ZipFile(io.BytesIO(payload)) as package:
        manifest = json.loads(package.read('manifest.json'))
        assert {'META-INF/manifest.mf', 'META-INF/mozilla.rsa'} <= set(package.namelist())
        files = {name: package.read(name) for name in package.namelist()}
    extension = manifest['browser_specific_settings']['gecko']['id']
    version = manifest['version']
    label = 'windows' if os.name == 'nt' else 'linux'
    summary = dict(core='camoufox-159.0-beta.43', sha256=digest, extension=extension, version=version,
                   platform=label, headed=args.gecko_headed,
                   scope='local signed XPI management' if managed else 'native qualification; no product-management claim')
    target_url = 'http://check.invalid/browse/extension-target'
    print('GECKO_SIGNED_XPI_AGENT_SHA256', hashlib.sha256(args.agent.read_bytes()).hexdigest(), flush=True)
    with HELPERS['fixture_home']('fury-gecko-xpi-') as directory, contextlib.ExitStack() as stack:
        home = Path(directory)
        if args.build_ui:
            build = runpy.run_path(str(HERE / 'verify-group-tree.py'))['build_embedded_ui']
            index = build(args.desktop, False)
            (home / 'embedded-index.html').write_text(index, encoding='utf-8')
            name = 'gecko-xpi-managed-index.html' if managed else 'gecko-xpi-qualification-index.html'
            (HERE.parent / 'dist-win' / name).write_text(index, encoding='utf-8')
        stack.enter_context(HELPERS['fixture_core'](home, args.gecko_root))
        scratch = home / 'scratch'
        scratch.mkdir()
        package = scratch / 'original.xpi'
        package.write_bytes(payload)
        tampered = scratch / 'tampered.xpi'
        altered = {**manifest, 'version': '99.0', 'permissions': ['storage', 'https://required.invalid/*'],
                   'optional_permissions': ['https://optional.invalid/*'],
                   'content_scripts': [dict(matches=['https://script.invalid/*'], js=['script.js'])],
                   'browser_specific_settings': {'gecko': {**manifest['browser_specific_settings']['gecko'],
                       'data_collection_permissions': {'required': ['websiteContent'], 'optional': ['locationInfo']}}}}
        tampered.write_bytes(archive({**files, 'manifest.json': json.dumps(altered).encode()}))
        unsigned = scratch / 'unsigned.xpi'
        unsigned.write_bytes(archive({name: body for name, body in files.items() if not name.startswith('META-INF/')}))
        temporary_id = f'{uuid.uuid4()}@fury.invalid'
        temporary_manifest = {**manifest, 'browser_specific_settings': {'gecko': {'id': temporary_id}}}
        temporary = scratch / 'temporary.xpi'
        temporary.write_bytes(archive({'manifest.json': json.dumps(temporary_manifest).encode()}))
        origin = stack.enter_context(HELPERS['serve'](HELPERS['origin']('198.18.0.1')))
        routes = {'check.invalid:80': origin.server_address}
        front = stack.enter_context(HELPERS['serve'](HELPERS['proxy']('fixture', 'fixture', routes)))
        agent = HELPERS['Agent'](args.agent.resolve(), args.core.resolve(), home)
        agent.env.update(TEMP=str(scratch), TMP=str(scratch), TMPDIR=str(scratch), MOZ_MARIONETTE='1',
                         MOZ_MARIONETTE_PREF_STATE_ACROSS_RESTARTS=json.dumps({'marionette.port': front.server_address[1], 'marionette.prefs.recommended': True}))
        profiles = []

        @contextlib.contextmanager
        def browser(profile):
            opened = agent.call('profile.launch', dict(id=profile, cdp=True, headless=not args.gecko_headed))
            try:
                with contextlib.closing(WS(opened['bidi_endpoint'], timeout=20)) as wire:
                    wire.call('session.new', dict(capabilities={}))
                    try:
                        yield wire
                    finally:
                        wire.call('session.end')
            finally:
                assert not agent.call('profile.stop', dict(id=profile)).get('forced'), 'Only a normal browser close qualifies persistence'

        def native_record(profile, present):
            root = home / 'profiles' / profile
            data = json.loads((root / 'extensions.json').read_text(encoding='utf-8'))
            records = [row for row in data['addons'] if row['id'] == extension]
            assert len(records) == int(present), 'Native addon inventory matches the requested operation'
            if present:
                record = records[0]
                assert record['version'] == version and record['active'] and not record['appDisabled'] and not record['userDisabled']
                assert record['signedState'] >= 2, 'Native signature verification must remain enabled'
                stored = Path(record['path']).resolve()
                assert stored.is_relative_to(root.resolve()) and stored.is_file()
                assert hashlib.sha256(stored.read_bytes()).hexdigest() == digest, 'Permanent storage preserves the signed archive byte for byte'
                return {key: record[key] for key in ('version', 'active', 'signedState', 'userDisabled', 'appDisabled')}

        saved_target_data = False

        def target_data(wire, seed):
            context = wire.call('browsingContext.getTree')['contexts'][0]['context']
            expression = """(async()=>{
              const seed=SEED;
              if(seed){localStorage.setItem('xpi_keep','FIXTURE_TARGET_STORAGE');
                document.cookie='xpi_target_keep=FIXTURE_TARGET_COOKIE; Max-Age=3600; SameSite=Lax';}
              const db=await new Promise((resolve,reject)=>{const q=indexedDB.open('xpi_keep',1);
                q.onupgradeneeded=()=>q.result.createObjectStore('kept');q.onsuccess=()=>resolve(q.result);q.onerror=()=>reject(q.error);});
              try{
                if(seed)await new Promise((resolve,reject)=>{const tx=db.transaction('kept','readwrite');
                  tx.objectStore('kept').put('FIXTURE_TARGET_IDB','keep');tx.oncomplete=resolve;tx.onerror=()=>reject(tx.error);});
                const kept=await new Promise((resolve,reject)=>{const q=db.transaction('kept').objectStore('kept').get('keep');
                  q.onsuccess=()=>resolve(q.result);q.onerror=()=>reject(q.error);});
                return JSON.stringify({idb:kept==='FIXTURE_TARGET_IDB',local:localStorage.getItem('xpi_keep')==='FIXTURE_TARGET_STORAGE',
                  cookie:document.cookie.split('; ').includes('xpi_target_keep=FIXTURE_TARGET_COOKIE')});
              }finally{db.close();}
            })()""".replace('SEED', 'true' if seed else 'false')
            value = wire.call('script.evaluate', dict(expression=expression, target=dict(context=context),
                awaitPromise=True, resultOwnership='none'))
            assert value['type'] == 'success', 'Target storage read succeeds'
            retained = json.loads(value['result']['value'])
            assert retained == dict(idb=True, local=True, cookie=True), f'Target Cookie/LS/IDB survive the native operation: {retained}'

        def restored_target(wire):
            def read():
                pages = wire.call('browsingContext.getTree')['contexts']
                if len(pages) != 1 or pages[0]['url'] != target_url:
                    return None
                ready = wire.call('script.evaluate', dict(expression="location.href === " + json.dumps(target_url)
                    + " && document.readyState === 'complete' && document.title === 'Fury two-hop verified'",
                    target=dict(context=pages[0]['context']), awaitPromise=True))
                return pages if ready.get('type') == 'success' and ready.get('result', {}).get('value') is True else None
            WAIT(read, 'Normal target reopen restores its business page without new startup/blank tabs', 15)
            if saved_target_data:
                target_data(wire, False)

        try:
            agent.start()
            persona = next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            fields = dict(id='', project_id=None, notes='', tags=[], status='', persona_id=persona, fp_seed=880,
                          proxy_id=None, allow_no_proxy=True, timezone='Etc/UTC', languages=['en-US'],
                          start_urls=[], overrides={'core_version': summary['core']}, last_opened_at=None)
            profiles = [agent.call('profiles.upsert', {**fields, 'name': f'Signed XPI fixture {index}', 'fp_seed': 880 + index})['id']
                        for index in range(2)]
            target, peer = profiles
            if args.gecko_store_addon:
                saved = agent.call('profiles.get', dict(id=target))
                agent.call('profiles.upsert', {**saved, 'allow_no_proxy': False})
                agent.call('extensions.preview', dict(profile_id=target, store_id=args.gecko_store_addon), error=True, code='ext.xpiStoreRoute')
                assert not front.targets and target not in agent.call('status')['running'], 'No implicit direct store request without route permission'
                agent.call('profiles.upsert', saved)
            agent.call('network.front_proxy.set', dict(enabled=True, kind='http', host='127.0.0.1',
                       port=front.server_address[1], username='fixture', password='fixture'))
            peer_cookie = dict(name='extension_peer', value='FIXTURE_PEER_COOKIE', domain='check.invalid', path='/',
                               expires=int(time.time()) + 3600, httpOnly=True, secure=False, sameSite='Lax')
            agent.call('profile.launch', dict(id=peer, cdp=True, headless=not args.gecko_headed))
            agent.call('page.navigate', dict(id=peer, url='http://check.invalid/browse/extension-peer'))
            agent.call('profile.cookies.import', dict(id=peer, cookies=[peer_cookie]))
            def peer_ready():
                page = agent.call('page.read', dict(id=peer))
                return page if page['url'] == 'http://check.invalid/browse/extension-peer' and page['title'] == 'Fury two-hop verified' else None
            peer_page = WAIT(peer_ready, 'Actual peer document finishes its initial navigation', 15)
            peer_cookies = agent.call('profile.cookies.export', dict(id=peer))['cookies']
            peer_marker = (home / 'profiles' / peer / 'MarionetteActivePort').read_bytes()
            target_root = home / 'profiles' / target
            target_root.mkdir(parents=True, exist_ok=True)
            (target_root / 'MarionetteActivePort').write_bytes(peer_marker)

            def peer_unchanged():
                assert peer in agent.call('status')['running']
                page = WAIT(peer_ready, 'Peer normal restoration finishes its original document', 15)
                assert (page['url'], page['title']) == (peer_page['url'], peer_page['title'])
                assert agent.call('profile.cookies.export', dict(id=peer))['cookies'] == peer_cookies
                inventory = json.loads((home / 'profiles' / peer / 'extensions.json').read_text(encoding='utf-8'))
                assert not any(row['id'] in (extension, temporary_id) for row in inventory['addons'])

            with browser(target) as wire:
                assert wire.call('webExtension.install', {'extensionData': {'type': 'archivePath', 'path': str(package)},
                                                        'moz:permanent': True}) == {'extension': extension}
                pages = wire.call('browsingContext.getTree')['contexts']
                assert len(pages) == 1 and pages[0]['url'].startswith('http://fury.invalid/'), 'Only first launch opens its own proof page'
                wire.call('browsingContext.navigate', dict(context=pages[0]['context'], url=target_url, wait='complete'))
                marker = target_root / 'MarionetteActivePort'
                assert marker.read_bytes() != peer_marker, 'Launch invalidates the peer native endpoint before creating its own'
                # Stop must use the fresh port retained by this run, even if a
                # stale file is copied over its marker after launch.
                marker.write_bytes(peer_marker)
            summary['installed'] = native_record(target, True)
            peer_unchanged()
            print('GECKO_SIGNED_XPI_PERMANENT: PASS (publisher bytes; native signature state; normal close; independent peer page/Cookie/run retained)', flush=True)
            print('GECKO_QUIT_ENDPOINT_ISOLATION: PASS (inherited conflicting controller configuration replaced; stale peer marker invalidated; Stop uses captured own endpoint; peer retained)', flush=True)
            with browser(target) as wire:
                restored_target(wire)
                for candidate in (tampered, unsigned):
                    try:
                        wire.call('webExtension.install', {'extensionData': {'type': 'archivePath', 'path': str(candidate)},
                                                           'moz:permanent': True})
                    except RuntimeError as error:
                        assert str(error).startswith('webExtension.install: invalid web extension'), 'Native signature rejection is required'
                    else:
                        raise AssertionError('A tampered/unsigned permanent addon must be rejected')
                assert wire.call('webExtension.install', {'extensionData': {'type': 'archivePath', 'path': str(temporary)}}) == {'extension': temporary_id}
            summary['after_rejected_updates'] = native_record(target, True)
            peer_unchanged()
            print('GECKO_SIGNED_XPI_FAILURE_PRESERVATION: PASS (same-ID tamper/unsigned updates refused; original version/hash/active state preserved; temporary unsigned control accepted)', flush=True)
            agent.call('profile.stop', dict(id=peer))
            first_pid = agent.process.pid
            agent.stop()
            agent.start()
            assert agent.process.pid != first_pid
            with browser(target) as wire:
                restored_target(wire)
                try:
                    wire.call('webExtension.uninstall', {'extension': temporary_id})
                except RuntimeError as error:
                    assert str(error).startswith('webExtension.uninstall: no such web extension')
                else:
                    raise AssertionError('A temporary addon must disappear after a normal restart')
                summary['after_new_agent'] = native_record(target, True)
                assert wire.call('webExtension.uninstall', {'extension': extension}) == {}
            native_record(target, False)
            with browser(target) as wire:
                restored_target(wire)
                try:
                    wire.call('webExtension.uninstall', {'extension': extension})
                except RuntimeError as error:
                    assert str(error).startswith('webExtension.uninstall: no such web extension')
                else:
                    raise AssertionError('A permanent uninstall must persist after restart')
            native_record(target, False)
            reopened = agent.call('profile.launch', dict(id=peer, cdp=True, headless=not args.gecko_headed))
            def peer_restored():
                tabs = agent.call('page.tabs', dict(id=peer, command={'action': 'list'}))['tabs']
                if len(tabs) != 1 or tabs[0]['url'] != peer_page['url']:
                    return None
                page = agent.call('page.read', dict(id=peer, tab_id=tabs[0]['id'], expected_run_id=reopened['run_id']))
                return page if page['url'] == peer_page['url'] and page['title'] == peer_page['title'] else None
            tab = WAIT(peer_restored, 'Normal peer reopen restores only its own business page', 15)
            assert tab['title'] == peer_page['title']
            assert agent.call('profile.cookies.export', dict(id=peer))['cookies'] == peer_cookies
            inventory = json.loads((home / 'profiles' / peer / 'extensions.json').read_text(encoding='utf-8'))
            assert not any(row['id'] in (extension, temporary_id) for row in inventory['addons'])
            print('GECKO_NORMAL_SESSION_RESTORE: PASS (three target restarts/new Agent/peer restart retain their exact pages; no repeated proof/blank tabs; Cookie preserved)', flush=True)
            if managed:
                with browser(target) as wire:
                    restored_target(wire)
                    target_data(wire, True)
                saved_target_data = True
                encoded = base64.b64encode(payload).decode()
                request = dict(profile_id=target, package_b64=encoded)
                before = contents(target_root)
                preview = agent.call('extensions.preview', request)
                assert preview['package']['id'] == extension and preview['package']['version'] == version
                assert preview['package']['sha256'] == digest and 'bytes' not in preview['package']
                assert contents(target_root) == before and target not in agent.call('status')['running']
                consent = dict(ack=True, sha256=digest, expected_revision=preview['expected_revision'])
                agent.call('extensions.install', request, error=True, code='ext.xpiConfirmRequired')
                agent.call('extensions.install', {**request, **consent, 'sha256': '0' * 64}, error=True, code='ext.xpiConfirmRequired')
                saved = agent.call('profiles.get', dict(id=target))
                agent.call('profiles.upsert', {**saved, 'name': saved['name'] + ' changed'})
                agent.call('extensions.install', {**request, **consent}, error=True, code='ext.xpiChanged')
                agent.call('profiles.upsert', saved)
                assert contents(target_root) == before, 'Rejected/cancelled reviews never launch or write browser data'
                with browser(target):
                    agent.call('extensions.preview', request, error=True, code='ext.restartHint')
                    agent.call('extensions.install', {**request, **consent}, error=True, code='ext.restartHint')
                    agent.call('extensions.remove', dict(profile_id=target, id=extension), error=True, code='ext.restartHint')
                print('GECKO_XPI_MANAGED_REVIEW: PASS (read-only manifest/hash/permissions; absent/wrong/stale consent and live target fenced)', flush=True)

                def install_original():
                    preview = agent.call('extensions.preview', request)
                    confirmed = {**request, 'ack': True, 'sha256': digest, 'expected_revision': preview['expected_revision']}
                    with ThreadPoolExecutor(max_workers=1) as pool:
                        work = pool.submit(agent.call, 'extensions.install', confirmed)
                        WAIT(lambda: list(home.glob('.fury-xpi-*')), 'Actual managed operation owns its staging before launching', 10)
                        for method, body in [('extensions.preview', request), ('profile.launch', dict(id=target, cdp=True)),
                                             ('profile.stop', dict(id=target)), ('extensions.remove', dict(profile_id=target, id=extension))]:
                            agent.call(method, body, error=True, code='profile.operationBusy')
                        peer_unchanged()
                        result = work.result(timeout=45)
                    assert (result['id'], result['version']) == (extension, version)
                    agent.call('extensions.install', confirmed, error=True, code='ext.xpiChanged')
                    assert target not in agent.call('status')['running']
                    native_record(target, True)
                    peer_unchanged()

                install_original()
                listed = agent.call('extensions.list', dict(profile_id=target))
                assert [(row['id'], row['version']) for row in listed] == [(extension, version)]
                everywhere = agent.call('extensions.list_all')
                assert any(row['id'] == extension and [p['id'] for p in row['profiles']] == [target] for row in everywhere)
                changed = base64.b64encode(tampered.read_bytes()).decode()
                update = agent.call('extensions.preview', dict(profile_id=target, package_b64=changed))
                assert update['package']['permissions'] == ['https://required.invalid/*', 'storage']
                assert update['package']['optional_permissions'] == ['https://optional.invalid/*']
                assert update['package']['content_scripts'] == ['https://script.invalid/*']
                assert update['package']['data_collection_required'] == ['websiteContent']
                assert update['package']['data_collection_optional'] == ['locationInfo']
                agent.call('extensions.install', dict(profile_id=target, package_b64=changed, ack=True,
                           sha256=update['package']['sha256'], expected_revision=update['expected_revision']), error=True, code='ext.xpiRejected')
                native_record(target, True)
                before = contents(target_root)
                agent.call('extensions.preview', dict(profile_id=target, package_b64=base64.b64encode(unsigned.read_bytes()).decode()),
                           error=True, code='ext.xpiUnsigned')
                assert contents(target_root) == before, 'Unsigned update is rejected before a browser opens'
                peer_unchanged()
                print('GECKO_XPI_MANAGED_INSTALL: PASS (ordinary IPC; exact permanent signed bytes/native active state; same-profile concurrent preview/start/stop/remove fenced; replay stale; local/global inventory; tampered/unsigned update retains original; independent peer retained)', flush=True)

                agent.call('profile.stop', dict(id=peer))
                agent.stop()
                agent.start()
                native_record(target, True)
                agent.call('profile.launch', dict(id=peer, cdp=True, headless=not args.gecko_headed))
                peer_unchanged()
                with browser(target) as wire:
                    restored_target(wire)
                native_record(target, True)
                amo = None
                if args.gecko_store_addon:
                    # Real TLS to Mozilla, through the original front and the
                    # target's authenticated exit. No fixture replaces AMO.
                    exit_proxy = stack.enter_context(HELPERS['serve'](HELPERS['proxy']('amo-fixture', 'p#a/b?c', {
                        'check.invalid:80': origin.server_address, 'addons.mozilla.org:443': ('addons.mozilla.org', 443)})))
                    exit_host = f'exit.invalid:{exit_proxy.server_address[1]}'
                    routes[exit_host] = exit_proxy.server_address
                    proxy_id = agent.call('proxies.upsert', dict(id='', name='AMO qualified exit', kind='http', host='exit.invalid',
                        port=exit_proxy.server_address[1], username='amo-fixture', password='p#a/b?c', last_country=None,
                        last_ip=None, last_timezone=None, last_location=None, rotate_url=None, checker_url=None))['id']
                    saved = agent.call('profiles.get', dict(id=target))
                    agent.call('profiles.upsert', {**saved, 'proxy_id': proxy_id, 'proxy': None})
                    before = contents(target_root)
                    count = len(exit_proxy.targets)
                    request_store = dict(profile_id=target, store_id=args.gecko_store_addon)
                    for invalid in ['https://127.0.0.1/firefox/addon/fixture/', 'https://addons.mozilla.org.evil.invalid/firefox/addon/fixture/']:
                        agent.call('extensions.preview', {**request_store, 'store_id': invalid}, error=True, code='ext.xpiStoreInvalid')
                    agent.call('extensions.preview', {**request_store, 'package_b64': encoded}, error=True, code='ext.xpiInvalid')
                    assert len(exit_proxy.targets) == count and contents(target_root) == before
                    failed_proxy = agent.call('proxies.upsert', dict(id='', name='AMO rejected auth fixture', kind='http', host='exit.invalid',
                        port=exit_proxy.server_address[1], username='amo-fixture', password='wrong-fixture', last_country=None,
                        last_ip=None, last_timezone=None, last_location=None, rotate_url=None, checker_url=None))['id']
                    agent.call('profiles.upsert', {**saved, 'proxy_id': failed_proxy, 'proxy': None})
                    agent.call('extensions.preview', request_store, error=True)
                    assert len(exit_proxy.targets) == count and contents(target_root) == before, 'Failed profile authentication has no direct store fallback or browser write'
                    agent.call('profiles.upsert', {**saved, 'proxy_id': proxy_id, 'proxy': None})
                    store_preview = agent.call('extensions.preview', request_store)
                    remote = store_preview['package']
                    remote_bytes = base64.b64decode(store_preview['package_b64'])
                    assert remote['sha256'] == hashlib.sha256(remote_bytes).hexdigest()
                    assert store_preview['source'].startswith('https://addons.mozilla.org/firefox/addon/')
                    assert 'addons.mozilla.org:443' in exit_proxy.targets[count:] and exit_host in front.targets
                    assert contents(target_root) == before and target not in agent.call('status')['running']
                    confirmed = dict(profile_id=target, package_b64=store_preview['package_b64'], ack=True,
                        sha256=remote['sha256'], expected_revision=store_preview['expected_revision'])
                    agent.call('extensions.install', {**confirmed, 'sha256': '0' * 64}, error=True, code='ext.xpiConfirmRequired')
                    downloads = exit_proxy.targets.count('addons.mozilla.org:443')
                    installed = agent.call('extensions.install', confirmed)
                    assert (installed['id'], installed['version']) == (remote['id'], remote['version'])
                    assert exit_proxy.targets.count('addons.mozilla.org:443') == downloads, 'Confirmation installs reviewed bytes without another store request'
                    native_path = target_root / 'extensions' / f"{remote['id']}.xpi"
                    assert hashlib.sha256(native_path.read_bytes()).hexdigest() == remote['sha256']
                    record = next(row for row in json.loads((target_root / 'extensions.json').read_text(encoding='utf-8'))['addons'] if row['id'] == remote['id'])
                    assert record['active'] and record['signedState'] >= 2
                    agent.call('extensions.install', confirmed, error=True, code='ext.xpiChanged')
                    with browser(target) as wire:
                        restored_target(wire)
                    assert hashlib.sha256(native_path.read_bytes()).hexdigest() == remote['sha256']
                    assert not agent.call('profile.stop', dict(id=peer)).get('forced')
                    previous_pid = agent.process.pid
                    agent.stop()
                    agent.start()
                    assert agent.process.pid != previous_pid
                    agent.call('profile.launch', dict(id=peer, cdp=True, headless=not args.gecko_headed))
                    peer_unchanged()
                    with browser(target) as wire:
                        restored_target(wire)
                    assert hashlib.sha256(native_path.read_bytes()).hexdigest() == remote['sha256'], 'Actual AMO addon persists through a new Agent'
                    assert agent.call('extensions.remove', dict(profile_id=target, id=remote['id'])) == {'removed': True}
                    assert not native_path.exists()
                    peer_unchanged()
                    amo = {**remote, 'slug': args.gecko_store_addon, 'source': store_preview['source']}
                    summary['amo'] = {**amo, 'route': 'authenticated profile exit through front relay', 'real_official_download': True}
                    print('GECKO_AMO_REAL_STORE: PASS (official live API/XPI; authenticated two-hop route; readonly preview/cancel; ID/version/size/SHA256; exact reviewed bytes installed without refetch; signed native state; stale replay/uninstall/reopen; target page/data and peer retained)', flush=True)
                if args.desktop:
                    (home / 'gecko-extension-product.json').write_text(json.dumps(dict(id=target, extension=extension,
                        name=manifest['name'], version=version, sha256=digest, package=str(package), peer=peer, amo=amo)), encoding='utf-8')
                    if os.name == 'nt':
                        IDENTITY['native'](args, agent, home, target, verifier='verify-extensions-panel.mjs')
                    else:
                        native_linux(args, agent, home, target)
                    native_record(target, True)
                    peer_unchanged()
                assert agent.call('extensions.remove', dict(profile_id=target, id=extension)) == {'removed': True}
                native_record(target, False)
                with browser(target) as wire:
                    restored_target(wire)
                assert agent.call('extensions.list', dict(profile_id=target)) == []
                peer_unchanged()
                assert not list(home.glob('.fury-xpi-*')), 'Success and native rejection reclaim owned staging'
                print('GECKO_XPI_MANAGED_RESTART_REMOVE: PASS (new Agent/native reopen; exact target page/Cookie/LS/IDB retained; native uninstall/reopen; peer retained; staging zero)', flush=True)
                summary['management'] = 'pass'
            elif args.desktop:
                assert os.name == 'nt', 'Native qualification currently uses the existing Windows harness'
                (home / 'gecko-session.json').write_text(json.dumps(dict(id=target, url=target_url)), encoding='utf-8')
                IDENTITY['native'](args, agent, home, 'session', verifier='verify-gecko.mjs')
                with browser(target) as wire:
                    restored_target(wire)
                peer_unchanged()
                print('GECKO_NORMAL_SESSION_NATIVE_READBACK: PASS (desktop normal start/switch/Stop twice in each theme/size; independent own-page readback; peer unchanged)', flush=True)
            print('GECKO_SIGNED_XPI_RESTART_UNINSTALL: PASS (new Agent/native browser retains signed version; temporary control gone; uninstall persists on another restart; peer Cookie/isolation retained)', flush=True)
            summary['result'] = 'pass'
        except Exception:
            if (home / 'runtime.log').is_file():
                purpose = 'managed' if managed else 'qualification'
                (HERE.parent / f'dist-win/gecko-xpi-{label}-{purpose}-agent-failure.log').write_bytes((home / 'runtime.log').read_bytes()[-24000:])
            raise
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for profile in agent.call('status')['running']:
                        agent.call('profile.stop', dict(id=profile))
            agent.stop()
    assert not home.exists(), 'Owned native qualification fixtures are reclaimed'
    mode = '-headed' if args.gecko_headed else ''
    purpose = 'management' if managed else 'qualification'
    (HERE.parent / f'dist-win/gecko-xpi-{label}{mode}-{purpose}.json').write_text(json.dumps(summary, indent=2), encoding='utf-8')
    print('GECKO_SIGNED_XPI_CLEANUP: PASS (owned browsers/Agent/relay/staging/link/fixture reclaimed; installed core retained)', flush=True)


def crx(payload, key):
    def varint(value):
        out = bytearray()
        while value > 127:
            out.append((value & 127) | 128)
            value >>= 7
        return bytes(out) + bytes([value])

    def field(number, value):
        return varint(number << 3 | 2) + varint(len(value)) + value

    public = base64.b64decode(key)
    header = field(2, field(1, public)) + field(10000, field(1, hashlib.sha256(public).digest()[:16]))
    return b'Cr24' + (3).to_bytes(4, 'little') + len(header).to_bytes(4, 'little') + header + payload


def contents(directory):
    return {str(p.relative_to(directory)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in directory.rglob('*') if p.is_file()}


def installed_page(opened, extension, version, seed=False, storage='ORIGINAL_STORAGE'):
    with contextlib.closing(WS(opened['ws_endpoint'], timeout=15)) as browser:
        target = browser.call('Target.createTarget', dict(url=f'chrome-extension://{extension}/page.html'))['targetId']
        session = browser.call('Target.attachToTarget', dict(targetId=target, flatten=True))['sessionId']

        def read(expression):
            result = browser.call('Runtime.evaluate', dict(expression=expression, awaitPromise=True, returnByValue=True), session)
            assert 'exceptionDetails' not in result, 'Actual extension evaluation succeeds'
            return result.get('result', {}).get('value')

        expected = f'chrome-extension://{extension}/page.html'
        WAIT(lambda: read(f'location.href === {json.dumps(expected)} && document.readyState === "complete" && typeof chrome.runtime === "object"'),
             'Actual extension page URL/document/API ready, not its initial about:blank document', 15)
        assert read('chrome.runtime.getManifest().version') == version
        if seed:
            assert read(f"chrome.storage.local.set({{preserved:{json.dumps(storage)}}}).then(()=>true)") is True
        assert read("chrome.storage.local.get('preserved').then(v=>v.preserved)") == storage
        browser.call('Target.closeTarget', dict(targetId=target))


@contextlib.contextmanager
def exclusive_file(path):
    import ctypes
    from ctypes import wintypes
    kernel = ctypes.WinDLL('kernel32', use_last_error=True)
    kernel.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p,
                                  wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
    kernel.CreateFileW.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    handle = kernel.CreateFileW(str(path), 0x80000000, 0, None, 3, 0x80, None)
    assert handle != wintypes.HANDLE(-1).value, f'Own fixture exclusive handle: {ctypes.get_last_error()}'
    try:
        yield
    finally:
        assert kernel.CloseHandle(handle)


def verify_copy(agent, home, fields):
    source = agent.call('profiles.upsert', {**fields, 'name': 'Extension copy source'})['id']
    target = agent.call('profiles.upsert', {**fields, 'name': 'Extension copy target'})['id']
    source_root, target_root = (home / 'profiles' / identifier for identifier in (source, target))
    files = package('2')
    manifest = json.loads(files['manifest.json'])
    manifest['name'] = 'Extension copy fixture'
    files['manifest.json'] = json.dumps(manifest).encode()
    installed = agent.call('extensions.install', dict(profile_id=source, package_b64=base64.b64encode(archive(files)).decode()))
    extension = installed['id']
    source_dir = source_root / 'Fury Extensions' / extension
    key = json.loads((source_dir / 'manifest.json').read_bytes())['key']
    agent.call('extensions.install', dict(profile_id=target, package_b64=base64.b64encode(archive(package('1', key))).decode()))
    for identifier, version, storage in ((source, '2', 'SOURCE_STORAGE'), (target, '1', 'TARGET_STORAGE')):
        opened = agent.call('profile.launch', dict(id=identifier, cdp=True, headless=True))
        installed_page(opened, extension, version, seed=True, storage=storage)
        agent.call('profile.stop', dict(id=identifier))
    target_dir = target_root / 'Fury Extensions' / extension
    alias = target_dir.with_name('by-hand')
    target_dir.rename(alias)

    def copy(state, failed=False):
        reply = agent.call('extensions.copy_with_state', dict(from_profile_id=source, ext_id=extension,
                           profile_ids=[target], with_state=state))
        assert reply['installed'] == ([] if failed else [target]), reply
        assert len(reply['skipped']) == int(failed), reply

    before = contents(target_root)
    original_source = contents(source_root)
    if os.name == 'nt':
        for state in (False, True):
            with exclusive_file(source_dir / 'page.html'):
                copy(state, failed=True)
            assert contents(target_root) == before, 'Source read failure must preserve the complete destination'
        print('EXTENSION_COPY_READ_FAILURE: PASS (actual IPC; source read denied; old alias/files and login store unchanged)', flush=True)
    sync = target_root / 'Default/Sync Extension Settings' / extension
    sync.parent.mkdir(parents=True, exist_ok=True)
    sync.write_bytes(b'OWNED NON-DIRECTORY FIXTURE')
    before = contents(target_root)
    copy(True, failed=True)
    assert contents(target_root) == before, 'A later invalid state path must preserve every destination component'
    sync.unlink()
    if os.name == 'nt':
        sync.mkdir()
        locked = sync / 'owned-locked-state'
        locked.write_bytes(b'RETAIN ORIGINAL STATE')
        before = contents(target_root)
        with exclusive_file(locked):
            copy(True, failed=True)
        assert contents(target_root) == before, 'Publication failure must restore earlier extension and state moves'
        print('EXTENSION_COPY_PUBLICATION_FAILURE: PASS (actual Windows lock; later state rename fails; all earlier moves restored)', flush=True)
    opened = agent.call('profile.launch', dict(id=target, cdp=True, headless=True))
    installed_page(opened, extension, '1', storage='TARGET_STORAGE')
    agent.call('profile.stop', dict(id=target))
    copy(False)
    assert not alias.exists() and target_dir.is_dir()
    opened = agent.call('profile.launch', dict(id=target, cdp=True, headless=True))
    installed_page(opened, extension, '2', storage='TARGET_STORAGE')
    agent.call('profile.stop', dict(id=target))
    for _ in range(2):
        copy(True)
        assert not sync.exists(), 'Successful state copy removes state absent from source'
        opened = agent.call('profile.launch', dict(id=target, cdp=True, headless=True))
        installed_page(opened, extension, '2', storage='SOURCE_STORAGE')
        agent.call('profile.stop', dict(id=target))
    assert contents(source_root) == original_source, 'The source profile is read only throughout copying'
    for root in (source_root, target_root):
        assert [path.name for path in (root / 'Fury Extensions').iterdir()] == [extension]
    (home / 'extension-copy.json').write_text(json.dumps(dict(source=source, target=target, extension=extension,
        original_package=base64.b64encode(archive(package('1', key))).decode())), encoding='utf-8')
    print('EXTENSION_COPY_PRESERVATION: PASS (invalid state, rollback/reopen; no-state retains target login; state replaces login; absent stores removed; repeat and source preservation; no transaction residue)', flush=True)


def gecko_targets(args, agent, home, fields, profile, peer, extension):
    gecko = agent.call('profiles.upsert', {**fields, 'name': 'Firefox extension fixture',
                      'overrides': {'core_version': 'camoufox-159.0-beta.43'}})['id']
    root = home / 'profiles' / gecko
    source = home / 'profiles' / profile / 'Fury Extensions' / extension
    key = json.loads((source / 'manifest.json').read_bytes())['key']
    files = [dict(path=path, b64=base64.b64encode(data).decode()) for path, data in package('3', key).items()]
    payload = base64.b64encode(archive(package('3', key))).decode()
    before = contents(root)
    for kind, code in ((dict(package_b64=payload), 'ext.xpiUnsigned'), (dict(files=files), 'ext.xpiInvalid')):
        agent.call('extensions.install', dict(profile_id=gecko, overrides={}, **kind),
                   error=True, code=code)
    batch = agent.call('extensions.install_many', dict(profile_ids=[gecko, peer, '../out'], package_b64=payload))
    assert batch['installed'] == [peer]
    assert batch['skipped'] == [dict(id=gecko, reason='core.extensionsUnsupported'),
                                dict(id='../out', reason='invalid profile id')]
    for state in (False, True):
        batch = agent.call('extensions.copy_with_state', dict(from_profile_id=profile, ext_id=extension,
                           profile_ids=[gecko, peer], with_state=state))
        assert batch['installed'] == [peer]
        assert batch['skipped'] == [dict(id=gecko, reason='core.extensionsUnsupported')]
    for inline in ({}, {gecko: dict(id=str(uuid.uuid4()), name='Spoofed inline route', kind='http',
                                   host='127.0.0.1', port=1, username='', password='', last_country=None,
                                   last_ip=None, rotate_url=None, checker_url=None)}):
        batch = agent.call('extensions.install_from_store', dict(profile_ids=[gecko], ext_id=extension, proxies=inline))
        assert batch['installed'] == [] and batch['routes'] == 0
        assert batch['skipped'] == [dict(id=gecko, reason='core.extensionsUnsupported')]
    assert contents(root) == before, 'Refused Firefox targets write no extension/profile files'
    marked = str(uuid.uuid4())
    marked_root = home / 'profiles' / marked
    marked_root.mkdir()
    (marked_root / '.fury-engine').write_text('gecko', encoding='utf-8')
    agent.call('extensions.install', dict(profile_id=marked, package_b64=payload),
               error=True, code='core.extensionsUnsupported')
    assert contents(marked_root) == {'.fury-engine': hashlib.sha256(b'gecko').hexdigest()}
    print('GECKO_EXTENSION_TARGETS: PASS (file/folder, mixed batch, both copy modes, Web Store zero fetches, actual saved engine, legacy marker and invalid path; Firefox files unchanged)', flush=True)

    # Reproduce a saved assignment from older Fury versions, then recover it
    # through the same removal API that the existing manager exposes.
    legacy = root / 'Fury Extensions' / extension
    shutil.copytree(source, legacy)
    error = agent.call('profile.launch', dict(id=gecko, cdp=True, headless=True), error=True)
    assert 'core.extensionsUnsupported' in error and gecko not in agent.call('status')['running']
    agent.call('extensions.remove', dict(profile_id=gecko, id=extension))
    assert not legacy.exists()
    for _ in range(2):
        opened = agent.call('profile.launch', dict(id=gecko, cdp=True, headless=True))
        assert opened['engine'] == 'gecko' and opened['bidi_endpoint']
        agent.call('page.navigate', dict(id=gecko, url='http://check.invalid/'))
        assert agent.call('page.read', dict(id=gecko))['url'].startswith('http://check.invalid/')
        agent.call('profile.stop', dict(id=gecko))
    print('GECKO_EXTENSION_RECOVERY: PASS (saved incompatible assignment remains removable; actual managed Firefox page, normal close and reopen succeed)', flush=True)
    if args.desktop:
        shutil.copytree(source, legacy)
        (home / 'extension-gecko.json').write_text(json.dumps(dict(id=gecko, extension=extension)), encoding='utf-8')


def gtk_package_controls(desktop, nodes, extension_id):
    """The same real chooser and consent path for local and team GTK fixtures."""
    from types import SimpleNamespace
    import gi
    gi.require_version("Atspi", "2.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import Atspi, Gdk, GLib
    linux = runpy.run_path(str(HERE / "verify-linux.py"))
    def beneath(node, parent):
        while node:
            if node == parent: return True
            node = node.get_parent()
        return False

    def has_text(node, text):
        if text in (node.get_name() or ''):
            return True
        interface = node.get_text_iface()
        return bool(interface and text in Atspi.Text.get_text(interface, 0, -1))

    def locate(label=None, roles=(), parent=None, enabled=True, focused=False):
        try:
            # WebKit static text can be unnamed and is not an enabled control.
            # Prefer the deepest text node so table callers retain its ancestry.
            for node in nodes() if roles else reversed(nodes()):
                if roles and node.get_role() not in roles: continue
                if label is not None:
                    matches = node.get_name() == label if roles else has_text(node, label)
                    if not matches: continue
                if parent is not None and not beneath(node, parent): continue
                state = node.get_state_set()
                if not state.contains(Atspi.StateType.SHOWING) and not (roles and state.contains(Atspi.StateType.VISIBLE)): continue
                if enabled and roles and not state.contains(Atspi.StateType.SENSITIVE): continue
                if focused and not state.contains(Atspi.StateType.FOCUSED): continue
                return node
        except GLib.GError as error:
            if error.domain != 'atspi_error': raise
        return None

    def find(label=None, roles=(), parent=None, focused=False):
        return WAIT(lambda: locate(label, roles, parent, focused=focused), f'GTK signed XPI control: {label}', 25)

    buttons = (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON)

    def click(label, parent=None, key=None):
        control = find(label, buttons, parent)
        if not control.get_state_set().contains(Atspi.StateType.SHOWING):
            assert control.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE), label
        if key is None:
            assert control.get_action_iface().do_action(0), label
        else:
            assert control.get_component_iface().grab_focus(), label
            linux['owned_window'](desktop.pid, key=key)
        return control

    def visible(text, parent=None):
        try:
            for node in nodes():
                if parent is not None and not beneath(node, parent): continue
                if not node.get_state_set().contains(Atspi.StateType.SHOWING): continue
                if has_text(node, text): return True
        except GLib.GError as error:
            if error.domain != 'atspi_error': raise
        return False

    def review_file(file):
        click('Add a signed .xpi…', key=Gdk.KEY_Return)
        chooser = find(roles=(Atspi.Role.FILE_CHOOSER,))
        title = chooser.get_name()
        linux['owned_window'](desktop.pid, key=Gdk.KEY_l, modifiers=(Gdk.KEY_Control_L,), title=title)
        field = find(roles=(Atspi.Role.ENTRY, Atspi.Role.TEXT), parent=chooser, focused=True)
        linux['type_input'](desktop.pid, field, str(file), window_title=title)
        click('Open', chooser)
        review = find('Review Firefox extension', (Atspi.Role.DIALOG,))
        digest = hashlib.sha256(file.read_bytes()).hexdigest()
        for text in (extension_id, digest, 'local original XPI file',
                     'Required permissions and hosts:', 'Optional permissions and hosts:',
                     'Content script sites:', 'Required data collection:', 'Optional data collection:'):
            WAIT(lambda text=text: visible(text, review), f'GTK exact extension consent: {text}', 12)
        if file.name == 'tampered.xpi':
            for text in ('99.0', 'https://required.invalid/*', 'https://optional.invalid/*',
                         'https://script.invalid/*', 'websiteContent', 'locationInfo'):
                assert visible(text, review), text
        return review

    return SimpleNamespace(find=find, locate=locate, click=click, visible=visible, review_file=review_file)


def native_linux(args, agent, home, profile):
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi, GLib
    linux = runpy.run_path(str(HERE / 'verify-linux.py'))
    focus = runpy.run_path(str(HERE / 'verify-focus.py'))
    args.native_log_name = 'extension-update-linux-native-desktop.log'
    with contextlib.ExitStack() as native:
        nodes, button, desktop = focus['native_linux_client'](args, agent, home, native)

        if (home / 'gecko-extension-product.json').is_file():
            gi.require_version('Gdk', '3.0')
            from gi.repository import Gdk
            fixture = json.loads((home / 'gecko-extension-product.json').read_text(encoding='utf-8'))
            assert fixture['id'] == profile
            root = home / 'profiles' / profile
            original = root / 'extensions' / f"{fixture['extension']}.xpi"
            args.native_log_name = 'gecko-xpi-linux-native-desktop.log'

            controls = gtk_package_controls(desktop, nodes, fixture['extension'])
            find, click, visible, review_file = (getattr(controls, name) for name in ('find', 'click', 'visible', 'review_file'))
            buttons = (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON)

            def installed(extension=fixture['extension'], digest=fixture['sha256']):
                records = json.loads((root / 'extensions.json').read_text(encoding='utf-8'))['addons']
                item = next((x for x in records if x['id'] == extension), None)
                path = root / 'extensions' / f'{extension}.xpi'
                return bool(item and item.get('active') and path.is_file()
                    and hashlib.sha256(path.read_bytes()).hexdigest() == digest)

            try:
                for width, height, theme in ((1280, 800, 'Light'), (900, 560, 'Dark')):
                    click('Settings'); click(theme); click('Done')
                    linux['capture_window'](desktop.pid, width, height, HERE.parent / f'dist-win/gecko-xpi-linux-{width}-before.png')
                    assert button('Extensions & disk', 'Signed XPI fixture 0').get_action_iface().do_action(0)
                    find(fixture['name'])
                    click('Remove')
                    WAIT(lambda: not original.exists(), 'GTK native uninstall removes the signed package', 45)
                    review = review_file(Path(fixture['package']))
                    click('Cancel', review, key=Gdk.KEY_Escape)
                    assert not original.exists(), 'Escape cancels without installing'
                    review = review_file(Path(fixture['package']))
                    click('Add', review, key=Gdk.KEY_Return)
                    WAIT(installed, 'GTK keyboard install publishes original signed bytes', 45)
                    review = review_file(home / 'scratch' / 'tampered.xpi')
                    click('Add', review, key=Gdk.KEY_Return)
                    WAIT(lambda: visible("Firefox rejected this permanent installation. Check the original signed package and its compatibility; the previous extension was preserved."), 'GTK rejected update recovery explanation', 45)
                    assert installed(), 'Rejected update preserves exact signed package'
                    linux['capture_window'](desktop.pid, width, height, HERE.parent / f'dist-win/gecko-xpi-linux-native-{width}.png')
                    click('Close')
                    assert button('Edit', 'Signed XPI fixture 0').get_action_iface().do_action(0)
                    assert find('Extensions', (Atspi.Role.PAGE_TAB,)).get_action_iface().do_action(0)
                    find(fixture['name']); click('Remove')
                    WAIT(lambda: not original.exists(), 'GTK editor removes the same native package', 45)
                    review = review_file(Path(fixture['package']))
                    click('Add', review, key=Gdk.KEY_Return)
                    WAIT(installed, 'GTK editor uses reviewed signed installation', 45)
                    find('Remove', buttons)
                    if fixture['amo']:
                        amo = fixture['amo']
                        editor = find(roles=(Atspi.Role.DIALOG,))
                        field = find(roles=(Atspi.Role.ENTRY,), parent=editor)
                        source = amo['source']
                        def store_review():
                            linux['type_input'](desktop.pid, field, source)
                            click('Add', editor)
                            review = find('Review Firefox extension', (Atspi.Role.DIALOG,))
                            for detail in (amo['id'], amo['version'], amo['sha256'], source, 'Mozilla Add-ons'):
                                assert visible(detail, review), detail
                            return review
                        review = store_review()
                        click('Cancel', review, key=Gdk.KEY_Escape)
                        remote = root / 'extensions' / f"{amo['id']}.xpi"
                        assert not remote.exists(), 'GTK store cancel has zero native writes'
                        review = store_review()
                        click('Add', review, key=Gdk.KEY_Return)
                        WAIT(lambda: installed(amo['id'], amo['sha256']), 'GTK official store publishes reviewed original bytes', 50)
                        assert installed(), 'Store addon preserves independent signed fixture'
                        find(amo['id'])
                        find('Remove', buttons, editor)
                        # WebKit flattens layout-only tables. Use the actual
                        # rendered row order, then independently check which
                        # original package was removed and which was retained.
                        rows = agent.call('extensions.list', dict(profile_id=profile))
                        removes = [node for node in nodes() if node.get_role() in buttons
                            and node.get_name() == 'Remove'
                            and node.get_state_set().contains(Atspi.StateType.SHOWING)]
                        removes.sort(key=lambda node: node.get_component_iface().get_extents(Atspi.CoordType.SCREEN).y)
                        assert len(removes) == len(rows) == 2
                        row = next(index for index, item in enumerate(rows) if item['id'] == amo['id'])
                        assert removes[row].get_action_iface().do_action(0)
                        WAIT(lambda: not remote.exists(), 'GTK store native uninstall', 45)
                        assert installed(), 'Native store removal retains the independently signed fixture'
                        find('Remove', buttons, editor)
                        print(f'GECKO_AMO_LINUX_NATIVE_{width}: PASS (original editor/real official network through target route; exact source/hash/native ID review; Escape cancellation; keyboard permanent install and native remove; other addon retained)', flush=True)
                    click('Cancel')
                    print(f'GECKO_XPI_LINUX_NATIVE_{width}: PASS (actual GTK/WebKit manager/editor; native file chooser; exact source/hash/permissions consent; Escape zero-write; keyboard signed install/uninstall; rejected update preserves original; theme/viewport)', flush=True)
            except BaseException:
                linux['capture_window'](desktop.pid, 1280, 800, HERE.parent / 'dist-win/gecko-xpi-linux-native-failed.png')
                summary = [(str(node.get_role()), node.get_name()) for node in nodes()]
                (HERE.parent / 'dist-win/gecko-xpi-linux-native-failed-controls.json').write_text(json.dumps(summary), encoding='utf-8')
                raise
            return

        def click(label, member=None):
            if label in ('Light', 'Dark'):
                control = WAIT(lambda: next((n for n in nodes() if n.get_role() == Atspi.Role.TOGGLE_BUTTON and n.get_name() == label), None),
                               'Actual GTK pressed-state theme control ' + label, 15)
            else:
                control = button(label, member)
            def ready():
                control.clear_cache()
                return control.get_state_set().contains(Atspi.StateType.SENSITIVE)
            WAIT(ready, f'Enabled actual GTK control {label}', 20)
            assert control.get_action_iface().do_action(0)

        def enabled(label):
            control = button(label)
            control.clear_cache()
            return control.get_state_set().contains(Atspi.StateType.SENSITIVE)

        for width, height, theme in [(1280, 800, 'Light'), (900, 560, 'Dark')]:
            click('Settings')
            click(theme)
            click('Done')
            click('Extensions & disk', 'Extension update fixture')
            WAIT(lambda: enabled('Add a .crx or .zip…'), 'Stopped GTK environment accepts extension updates', 15)
            assert enabled('Add a folder…') and enabled('Remove')
            click('Close')
            click('Start and switch', 'Extension update fixture')
            WAIT(lambda: profile in agent.call('status')['running'], 'Actual GTK start enters managed running state', 25)
            click('Extensions & disk', 'Extension update fixture')
            try:
                WAIT(lambda: not enabled('Add a .crx or .zip…'), 'Actual GTK running state protects extension files', 15)
            except AssertionError:
                linux['capture_window'](desktop.pid, width, height, HERE.parent / 'dist-win/extension-update-linux-native-failed.png')
                raise
            assert not enabled('Add a folder…') and not enabled('Remove') and enabled('Close')
            hint = 'Close this environment before adding, updating, or removing extensions.'

            def explained():
                try:
                    for node in nodes():
                        if hint in (node.get_name() or ''):
                            return True
                        text = node.get_text_iface()
                        if text and hint in Atspi.Text.get_text(text, 0, -1):
                            return True
                except GLib.GError as error:
                    if error.domain != 'atspi_error':
                        raise
                return False

            WAIT(explained, 'Actual GTK explanation names normal close, not deferred live mutation', 15)
            linux['capture_window'](desktop.pid, width, height, HERE.parent / f'dist-win/extension-update-linux-native-{width}.png')
            click('Close')
            click('Stop', 'Extension update fixture')
            WAIT(lambda: profile not in agent.call('status')['running'], 'Actual GTK normal stop', 25)
            click('Extensions & disk', 'Extension update fixture')
            WAIT(lambda: enabled('Add a .crx or .zip…'), 'GTK controls recover after normal stop', 15)
            agent.call('profile.launch', dict(id=profile, cdp=True, headless=True))
            WAIT(lambda: not enabled('Add a .crx or .zip…'), 'Open GTK modal follows an external launch', 15)
            agent.call('profile.stop', dict(id=profile))
            WAIT(lambda: enabled('Add a .crx or .zip…'), 'Open GTK modal follows an external stop', 15)
            click('Close')
            print(f'EXTENSION_LINUX_NATIVE_{width}: PASS (actual GTK/WebKit controls; normal and external start/stop update the open modal; running install/remove protection; explanation/usable close/recovery; real light/dark captures)', flush=True)


def run(args):
    label = 'windows' if os.name == 'nt' else 'linux'
    print('EXTENSION_AGENT_SHA256', IDENTITY['hashlib'].sha256(args.agent.read_bytes()).hexdigest(), flush=True)
    # The private Linux parent is already a nested session. Keep Chromium's
    # TMPDIR/SingletonSocket below the OS AF_UNIX path bound.
    with HELPERS['fixture_home']('fury-e-') as directory, contextlib.ExitStack() as stack:
        home = Path(directory)
        if args.build_ui:
            build = runpy.run_path(str(HERE / 'verify-group-tree.py'))['build_embedded_ui']
            (home / 'embedded-index.html').write_text(build(args.desktop, False), encoding='utf-8')
        if args.gecko_root:
            stack.enter_context(HELPERS['fixture_core'](home, args.gecko_root))
        scratch = home / 'scratch'
        scratch.mkdir()
        origin = stack.enter_context(HELPERS['serve'](HELPERS['origin']('198.18.0.1')))
        front = stack.enter_context(HELPERS['serve'](HELPERS['proxy']('fixture', 'fixture', {'check.invalid:80': origin.server_address})))
        agent = HELPERS['Agent'](args.agent.resolve(), args.core.resolve(), home)
        agent.env.update(TEMP=str(scratch), TMP=str(scratch), TMPDIR=str(scratch))
        try:
            agent.start()
            original_pid = agent.process.pid
            agent.call('network.front_proxy.set', dict(enabled=True, kind='http', host='127.0.0.1',
                       port=front.server_address[1], username='fixture', password='fixture'))
            persona = next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            fields = dict(id='', project_id=None, name='Extension update fixture', notes='', tags=[], status='',
                          persona_id=persona, fp_seed=38133, proxy_id=None, allow_no_proxy=True, timezone='Etc/UTC',
                          languages=['en-US', 'en'], start_urls=['about:blank'], overrides={}, last_opened_at=None)
            profile = agent.call('profiles.upsert', fields)['id']
            peer = agent.call('profiles.upsert', {**fields, 'name': 'Extension batch peer'})['id']
            verify_copy(agent, home, fields)

            def install(payload, error=False, code=None):
                return agent.call('extensions.install', dict(profile_id=profile, package_b64=base64.b64encode(payload).decode()),
                                  error=error, code=code)

            extension = install(archive(package('1')))['id']
            root = home / 'profiles' / profile / 'Fury Extensions'
            installed = root / extension
            key = json.loads((installed / 'manifest.json').read_bytes())['key']
            original = contents(installed)
            opened = agent.call('profile.launch', dict(id=profile, cdp=True, headless=True))
            installed_page(opened, extension, '1', seed=True)
            install(archive(package('2', key)), error=True, code='ext.restartHint')
            agent.call('extensions.remove', dict(profile_id=profile, id=extension), error=True, code='ext.restartHint')
            assert contents(installed) == original
            batch = agent.call('extensions.install_many', dict(profile_ids=[profile, peer],
                               package_b64=base64.b64encode(archive(package('2', key))).decode()))
            assert batch['installed'] == [peer] and batch['skipped'] == [dict(id=profile, reason='open')]
            installed_page(opened, extension, '1')
            agent.call('profile.stop', dict(id=profile))
            print('EXTENSION_OPEN_AND_BATCH: PASS (running install/remove zero writes; stopped batch member independently updated)', flush=True)

            good = archive(package('2', key), zipfile.ZIP_STORED)
            offsets = bytearray(good)
            end = offsets.rindex(b'PK\x05\x06')
            offsets[end + 16:end + 20] = b'\xff' * 4
            checksum = bytearray(good)
            checksum[30 + len('manifest.json')] ^= 1
            repeated = bytearray(good[:end] + good[int.from_bytes(good[end + 16:end + 20], 'little'):end] + good[end:])
            repeated_end = len(repeated) - 22
            central = int.from_bytes(good[end + 16:end + 20], 'little')
            count = int.from_bytes(good[end + 10:end + 12], 'little') * 2
            repeated[repeated_end + 8:repeated_end + 12] = count.to_bytes(2, 'little') * 2
            repeated[repeated_end + 12:repeated_end + 16] = ((end - central) * 2).to_bytes(4, 'little')
            mismatched = bytearray(good)
            mismatched[30] = ord('M')
            invalid = [bytes(offsets), bytes(checksum), good[:18], archive({'manifest.json': b'[]'}),
                       archive({'manifest.json': b'not json'}), archive({'worker.js': b'// missing manifest'}),
                       archive({'../escape': b'out', **package('2', key)}),
                       archive({'manifest.json': b'{}', 'MANIFEST.JSON': b'{}'}), bytes(repeated), bytes(mismatched)]
            for index, payload in enumerate(invalid):
                install(payload, error=True)
                install(crx(payload, key), error=True)
                assert agent.process.pid == original_pid and agent.process.poll() is None
                agent.call('status')
                assert contents(installed) == original, f'Original extension preserved after invalid package {index}'
                assert [p.name for p in root.iterdir()] == [extension]
                # Agent and browsers share TEMP. UUID .tmp files are not the
                # installer's Source::new-owned staging roots; the enclosing
                # fixture reclaims other consumers' scratch after they exit.
                remaining = sorted(path.name for path in scratch.iterdir() if path.name.startswith('fury-ext-stage-'))
                assert remaining == [], f'Refused package scratch reclaimed immediately: {remaining}'
            assert not (home / 'escape').exists()
            opened = agent.call('profile.launch', dict(id=profile, cdp=True, headless=True))
            installed_page(opened, extension, '1')
            agent.call('profile.stop', dict(id=profile))
            print(f'EXTENSION_REJECTED_PACKAGES: PASS ({len(invalid) * 2} real ZIP/CRX failures; same Agent alive; original version/files/storage retained; no candidate residue)', flush=True)

            updated = install(crx(archive(package('2', key)), key))
            assert updated['id'] == extension and updated['version'] == '2' and not (installed / 'version-1.txt').exists()
            opened = agent.call('profile.launch', dict(id=profile, cdp=True, headless=True))
            installed_page(opened, extension, '2')
            agent.call('profile.stop', dict(id=profile))
            files = [dict(path=name, b64=base64.b64encode(value).decode()) for name, value in package('3', key).items()]
            updated = agent.call('extensions.install', dict(profile_id=profile, files=files))
            assert updated['id'] == extension and updated['version'] == '3' and not (installed / 'version-2.txt').exists()
            opened = agent.call('profile.launch', dict(id=profile, cdp=True, headless=True))
            installed_page(opened, extension, '3')
            agent.call('profile.stop', dict(id=profile))
            assert list(scratch.iterdir()) == [], f'Browser/installer scratch after normal close: {[p.name for p in scratch.iterdir()]}'
            assert [p.name for p in root.iterdir()] == [extension], f'Extension publication residue: {[p.name for p in root.iterdir()]}'
            print('EXTENSION_REPLACEMENT: PASS (actual CRX and directory upgrades; identity/storage preserved; obsolete resources removed; normal close/reopen)', flush=True)
            if args.gecko_root:
                gecko_targets(args, agent, home, fields, profile, peer, extension)
            if args.desktop:
                (home / 'extension-valid.zip').write_bytes(archive(package('4', key)))
                (home / 'extension-invalid.zip').write_bytes(bytes(checksum))
                if os.name == 'nt':
                    IDENTITY['native'](args, agent, home, profile, 'verify-extensions-panel.mjs')
                else:
                    native_linux(args, agent, home, profile)
                # Normal desktop quit is allowed to stop its idle Agent. Start
                # the same isolated data owner deliberately, not by racing the
                # shell's pending last-profile shutdown notification.
                agent.stop()
                agent.start()
                opened = agent.call('profile.launch', dict(id=profile, cdp=True, headless=True))
                installed_page(opened, extension, '4' if os.name == 'nt' else '3')
                agent.call('profile.stop', dict(id=profile))
                if os.name == 'nt':
                    copied = json.loads((home / 'extension-copy.json').read_text(encoding='utf-8'))
                    opened = agent.call('profile.launch', dict(id=copied['target'], cdp=True, headless=True))
                    installed_page(opened, copied['extension'], '2', storage='SOURCE_STORAGE')
                    agent.call('profile.stop', dict(id=copied['target']))
                    print('EXTENSION_COPY_NATIVE_READBACK: PASS (normal native copy persisted source version and login through manager exit and new Agent)', flush=True)
                print('EXTENSION_NATIVE_PERSISTENCE: PASS (normal manager exit; same isolated data reopened by a new Agent; actual extension version/storage retained)', flush=True)
            agent.call('extensions.remove', dict(profile_id=profile, id=extension))
            assert agent.call('extensions.list', dict(profile_id=profile)) == []
        except Exception:
            evidence = HERE.parent / f'dist-win/extension-update-{label}-agent-failure.log'
            if (home / 'runtime.log').is_file():
                evidence.write_bytes((home / 'runtime.log').read_bytes()[-24000:])
            raise
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for profile in agent.call('status')['running']:
                        agent.call('profile.stop', dict(id=profile))
            agent.stop()
    assert not home.exists(), 'Disposable extension fixture reclaimed'
    print(f'EXTENSION_{label.upper()}_CLEANUP: PASS (owned Agent/browser exited; staging and fixture root removed)', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', type=Path, required=True)
    parser.add_argument('--core', type=Path, required=True)
    parser.add_argument('--desktop', type=Path)
    parser.add_argument('--gecko-root', type=Path)
    parser.add_argument('--qualify-gecko-xpi', type=Path, help='Run native signed permanent-XPI qualification separately from product support')
    parser.add_argument('--manage-gecko-xpi', type=Path, help='Verify local signed XPI product preview/install/inventory/remove and optional native UI')
    parser.add_argument('--gecko-store-addon', help='Also qualify an actual AMO addon through the target proxy and existing native editor')
    parser.add_argument('--gecko-xpi-sha256', default='1594dd69f74fb8d0ae29744353fd59ae3871f93fa0ac1523ad5442448e072f50',
                        help='Independently verified signed archive digest; default pins the Mozilla WPT signed fixture')
    parser.add_argument('--gecko-headed', action='store_true', help='Use ordinary visible Firefox windows for native XPI/session qualification')
    parser.add_argument('--build-ui', action='store_true')
    args = parser.parse_args()
    if args.build_ui and not args.desktop:
        parser.error('--build-ui requires --desktop')
    if args.gecko_store_addon and not args.manage_gecko_xpi:
        parser.error('--gecko-store-addon requires --manage-gecko-xpi')
    if args.qualify_gecko_xpi and args.manage_gecko_xpi:
        parser.error('Choose qualification or management, not both')
    if (args.qualify_gecko_xpi or args.manage_gecko_xpi) and not args.gecko_root:
        parser.error('Gecko XPI verification requires --gecko-root')
    if args.gecko_headed and not (args.qualify_gecko_xpi or args.manage_gecko_xpi):
        parser.error('--gecko-headed requires Gecko XPI verification')
    if args.qualify_gecko_xpi or args.manage_gecko_xpi:
        qualify_signed_gecko(args)
    else:
        run(args)
