#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual extension package failure/replacement journeys, disposable data only."""
import argparse
import base64
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import shutil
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
    for kind in (dict(package_b64=payload), dict(files=files)):
        agent.call('extensions.install', dict(profile_id=gecko, overrides={}, **kind),
                   error=True, code='core.extensionsUnsupported')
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


def native_linux(args, agent, home, profile):
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi, GLib
    linux = runpy.run_path(str(HERE / 'verify-linux.py'))
    focus = runpy.run_path(str(HERE / 'verify-focus.py'))
    args.native_log_name = 'extension-update-linux-native-desktop.log'
    with contextlib.ExitStack() as native:
        nodes, button, desktop = focus['native_linux_client'](args, agent, home, native)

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
                assert list(scratch.iterdir()) == [], 'Refused package scratch reclaimed immediately'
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
    parser.add_argument('--build-ui', action='store_true')
    args = parser.parse_args()
    if args.build_ui and not args.desktop:
        parser.error('--build-ui requires --desktop')
    run(args)
